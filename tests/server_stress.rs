//! Many clients at once, in every mode: invariants that only break under
//! concurrency (a leaderboard read between two players' updates, games
//! stalling each other, a misbehaving client taking others down).

mod support;

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};


use support::{Conn, Mode, TestServer, assert_consistent, parse_frame, run_bot};

for_each_mode!(
    leaderboard_is_always_consistent,
    many_concurrent_games,
);

/// Bots play back to back while another client polls `LEADERBOARD`. Every
/// snapshot must be zero-sum with balanced wins and losses.
fn leaderboard_is_always_consistent(mode: Mode) {
    let server = TestServer::with_max_ticks(mode, 90);
    let stop = Arc::new(AtomicBool::new(false));
    let addr = server.addr;

    let bots: Vec<_> = (0..12)
        .map(|i| {
            let stop = Arc::clone(&stop);
            thread::spawn(move || {
                let name = format!("bot{i}");
                // Half hard-drop (fast games, decisive results), half idle.
                let hard = i % 2 == 0;
                run_bot(addr, &name, &stop, move |_| hard.then_some('H'))
            })
        })
        .collect();

    let poller = {
        let stop = Arc::clone(&stop);
        thread::spawn(move || {
            let mut conn = Conn::connect(addr);
            let mut snapshots = 0;
            while !stop.load(Ordering::SeqCst) {
                assert_consistent(&conn.leaderboard());
                snapshots += 1;
            }
            snapshots
        })
    };

    thread::sleep(Duration::from_secs(6));
    stop.store(true, Ordering::SeqCst);
    let games: usize = bots.into_iter().map(|b| b.join().unwrap().games.len()).sum();
    let snapshots = poller.join().unwrap();
    assert!(games >= 12, "only {games} player-games finished");
    assert!(snapshots > 50, "only {snapshots} leaderboard snapshots");

    thread::sleep(Duration::from_millis(200));
    let rows = server.leaderboard();
    assert_eq!(rows.len(), 12);
    assert_consistent(&rows);
    let played: u64 = rows
        .iter()
        .map(|r| {
            let row = support::parse_row(r);
            row.wins + row.losses + row.draws
        })
        .sum();
    assert_eq!(played as usize, games, "every finished game is on the leaderboard");
}

/// Lots of games at once all tick, finish and get recorded.
fn many_concurrent_games(mode: Mode) {
    const GAMES: usize = 24;
    let server = TestServer::with_max_ticks(mode, 120);
    let server_ref = &server;
    let barrier = Barrier::new(2 * GAMES);
    let started = Instant::now();
    // Every bot queues at once; who plays whom is up to the matchmaker.
    let results: Vec<(u64, usize, String)> = thread::scope(|s| {
        let handles: Vec<_> = (0..2 * GAMES)
            .map(|i| {
                let barrier = &barrier;
                s.spawn(move || {
                    let name = format!("bot{i}");
                    let mut conn = server_ref.connect();
                    conn.register(&name);
                    barrier.wait();
                    conn.matchmake(&name);
                    let (_, seed) = conn.await_game_start();
                    let mut frames = 0;
                    let outcome = loop {
                        let line = conn.recv();
                        match parse_frame(&line) {
                            Some(_) => frames += 1,
                            None => break line,
                        }
                    };
                    (seed, frames, outcome)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "{GAMES} concurrent 2-second games took {:?}",
        started.elapsed()
    );
    for (_, frames, outcome) in &results {
        assert_eq!(*frames, 120);
        assert_eq!(outcome, "GAMEOVER DRAW");
    }
    let seeds: HashSet<u64> = results.iter().map(|r| r.0).collect();
    assert_eq!(seeds.len(), GAMES, "each game's two players share a seed");

    let traces = server.wait_for_traces(GAMES);
    assert_eq!(traces.len(), GAMES);
    let trace_seeds: HashSet<u64> = traces.iter().map(|t| t.seed).collect();
    assert_eq!(trace_seeds, seeds);
    assert_eq!(server.wait_for_tick_stats(GAMES).len(), GAMES);
}
