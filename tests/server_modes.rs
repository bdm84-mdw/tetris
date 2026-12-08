//! Requirements specific to each concurrency paradigm.
//!
//! - multi-process: one child process per game, and no threads anywhere.
//! - threads and async: a single process.
//!
//! The async rule "never block the runtime" is enforced by clippy
//! (`await_holding_lock = "deny"` in Cargo.toml) and by the timing tests.

mod support;

use std::thread;
use std::time::{Duration, Instant};

use support::{Mode, TestServer, child_pids, play_game, start_game, thread_count};

#[test]
fn multi_process_runs_each_game_in_a_single_threaded_child() {
    let server = TestServer::with_max_ticks(Mode::MultiProcess, 300);
    let games: Vec<_> = (0..3)
        .map(|g| start_game(&server, &format!("a{g}"), &format!("b{g}")))
        .collect();
    thread::sleep(Duration::from_millis(300));

    let children = child_pids(server.pid());
    assert!(
        children.len() >= 3,
        "expected a child process per running game, found {children:?}"
    );
    for pid in std::iter::once(server.pid()).chain(children) {
        assert_eq!(thread_count(pid), 1, "process {pid} must have exactly one thread");
    }
    drop(games);
}

#[test]
fn multi_process_reaps_finished_games() {
    let server = TestServer::with_max_ticks(Mode::MultiProcess, 20);
    for g in 0..3 {
        let mut players = start_game(&server, &format!("a{g}"), &format!("b{g}"));
        play_game(&mut players, |_, _| None);
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let children = child_pids(server.pid());
        if children.is_empty() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "finished games left child processes (zombies?): {children:?}"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn threads_mode_is_a_single_process() {
    single_process(Mode::Threads);
}

#[test]
fn async_mode_is_a_single_process() {
    single_process(Mode::Async);
}

fn single_process(mode: Mode) {
    let server = TestServer::with_max_ticks(mode, 300);
    let games: Vec<_> = (0..3)
        .map(|g| start_game(&server, &format!("a{g}"), &format!("b{g}")))
        .collect();
    thread::sleep(Duration::from_millis(300));
    assert_eq!(child_pids(server.pid()), Vec::<u32>::new(), "{mode:?} must not spawn processes");
    drop(games);
}
