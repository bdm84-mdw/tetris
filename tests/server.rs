//! The protocol, end to end, against the real server binary in every mode.
//! These tests use a bare line-level client, so they check exactly what the
//! staff client will see.

mod support;

use std::thread;
use std::time::{Duration, Instant};

use support::{
    Conn, Mode, Replay, TestServer, input, outcomes_from_top_out, parse_frame, play_game, replay,
    start_game,
};

for_each_mode!(
    register_then_duplicate,
    invalid_registrations_get_err,
    leaderboard_starts_empty,
    leaderboard_format,
    large_leaderboard_reply_is_complete,
    matchmake_unregistered_gets_err,
    matchmake_twice_gets_err,
    matchmake_while_in_game_gets_err,
    malformed_lines_get_err_and_connection_stays_open,
    overlong_line_gets_one_err,
    input_outside_a_game_gets_err,
    game_start_pairs_two_bots,
    max_ticks_ends_in_a_draw,
    inputs_are_applied_in_order,
    extra_inputs_in_a_tick_are_discarded,
    malformed_input_in_game_is_ignored,
    top_out_loses_and_updates_leaderboard,
    disconnect_mid_game_loses,
    disconnect_while_queued_leaves_the_queue,
    silent_and_partial_clients_do_not_stall_games,
    same_connection_can_play_again,
    leaderboard_survives_restart,
    trace_and_tick_stats_share_a_game_id,
    tick_stats_format,
);

const SHORT: Duration = Duration::from_millis(300);

// ---- Control commands ---------------------------------------------------------------

fn register_then_duplicate(mode: Mode) {
    let server = TestServer::start(mode);
    let mut c = server.connect();
    c.send("REGISTER tetris-bot-101");
    c.expect("OK");
    c.send("REGISTER tetris-bot-101");
    c.expect("ERR");
    let mut other = server.connect();
    other.send("REGISTER tetris-bot-101");
    other.expect("ERR");
    other.send("REGISTER tetris-bot-102");
    other.expect("OK");
}

fn invalid_registrations_get_err(mode: Mode) {
    let server = TestServer::start(mode);
    let mut c = server.connect();
    let long = "x".repeat(33);
    for line in ["REGISTER", "REGISTER a b", &format!("REGISTER {long}")] {
        c.send(line);
        assert_eq!(c.recv(), "ERR", "{line:?}");
    }
    // Exactly 32 characters is fine.
    c.send(&format!("REGISTER {}", "x".repeat(32)));
    c.expect("OK");
}

fn leaderboard_starts_empty(mode: Mode) {
    let server = TestServer::start(mode);
    let mut c = server.connect();
    c.send("LEADERBOARD");
    c.expect("LEADERBOARD 0");
    c.expect_silence(SHORT);
}

fn leaderboard_format(mode: Mode) {
    let server = TestServer::start(mode);
    let mut c = server.connect();
    c.register("bob");
    c.register("alice");
    c.send("LEADERBOARD");
    c.expect("LEADERBOARD 2");
    c.expect("1 alice 1000.000 0 0 0");
    c.expect("2 bob 1000.000 0 0 0");
    c.expect_silence(SHORT);
}

/// A reply bigger than a socket buffer, to a client that isn't reading yet,
/// arrives whole and in order once it reads.
fn large_leaderboard_reply_is_complete(mode: Mode) {
    const BOTS: usize = 20_000;
    let server = TestServer::start(mode);
    let mut c = server.connect();
    let registrations: String = (0..BOTS).map(|i| format!("REGISTER bot-with-a-long-name-{i:05}\n")).collect();
    c.send_raw(registrations.as_bytes());
    for _ in 0..BOTS {
        c.expect("OK");
    }
    c.send("LEADERBOARD");
    c.send("LEADERBOARD");
    thread::sleep(SHORT); // let the server's writes fill the socket buffers
    for _ in 0..2 {
        let rows = c.leaderboard_reply();
        assert_eq!(rows.len(), BOTS);
        assert_eq!(rows[0], "1 bot-with-a-long-name-00000 1000.000 0 0 0");
        assert_eq!(rows[BOTS - 1], format!("{BOTS} bot-with-a-long-name-{:05} 1000.000 0 0 0", BOTS - 1));
    }
    c.send("LEADERBOARD");
    c.expect(&format!("LEADERBOARD {BOTS}"));
}

fn matchmake_unregistered_gets_err(mode: Mode) {
    let server = TestServer::start(mode);
    let mut c = server.connect();
    c.send("MATCHMAKE nobody");
    c.expect("ERR");
}

fn matchmake_twice_gets_err(mode: Mode) {
    let server = TestServer::start(mode);
    let mut c = server.connect();
    c.register("alice");
    c.matchmake("alice");
    c.send("MATCHMAKE alice");
    c.expect("ERR");
    let mut other = server.connect();
    other.send("MATCHMAKE alice");
    other.expect("ERR");
}

fn matchmake_while_in_game_gets_err(mode: Mode) {
    let server = TestServer::start(mode);
    let [p0, _p1] = start_game(&server, "alice", "bob");
    let mut other = server.connect();
    other.send(&format!("MATCHMAKE {}", p0.name));
    other.expect("ERR");
}

fn malformed_lines_get_err_and_connection_stays_open(mode: Mode) {
    let server = TestServer::start(mode);
    let mut c = server.connect();
    let lines: [&[u8]; 9] = [
        b"\n",
        b"HELLO\n",
        b"register alice\n",
        b"REGISTER\n",
        b"MATCHMAKE\n",
        b"LEADERBOARD now\n",
        b"INPUT X\n",
        b"\xff\xfe\n",
        b"REGISTER b\xc3\xb3b\n",
    ];
    for line in lines {
        c.send_raw(line);
        assert_eq!(c.recv(), "ERR", "{:?}", String::from_utf8_lossy(line));
    }
    c.send("LEADERBOARD");
    c.expect("LEADERBOARD 0");
}

fn overlong_line_gets_one_err(mode: Mode) {
    let server = TestServer::start(mode);
    let mut c = server.connect();
    c.send(&format!("REGISTER {}", "a".repeat(10_000)));
    c.expect("ERR");
    c.send("LEADERBOARD");
    c.expect("LEADERBOARD 0");
}

fn input_outside_a_game_gets_err(mode: Mode) {
    let server = TestServer::start(mode);
    let mut c = server.connect();
    c.send("INPUT L");
    c.expect("ERR");
    c.register("alice");
    c.matchmake("alice");
    c.send("INPUT L");
    c.expect("ERR");
}

// ---- Games -------------------------------------------------------------------------

fn game_start_pairs_two_bots(mode: Mode) {
    let server = TestServer::start(mode);
    // start_game checks QUEUING, then GAME_START with ids 0 and 1 and one seed.
    let [p0, p1] = start_game(&server, "tetris-bot-101", "tetris-bot-102");
    assert_eq!((p0.id, p1.id), (0, 1));
}

fn max_ticks_ends_in_a_draw(mode: Mode) {
    let server = TestServer::with_max_ticks(mode, 30);
    let mut players = start_game(&server, "alice", "bob");
    let seed = players[0].seed;
    let log = play_game(&mut players, |_, _| None);

    assert_eq!(log.frames[0].len(), 30, "ticks 0..=29");
    assert!(log.frames[0].iter().all(|f| f.actions == ['E', 'E']));
    assert_eq!(log.outcomes, ["DRAW", "DRAW"]);

    let traces = server.wait_for_traces(1);
    assert_eq!(traces.len(), 1);
    assert_eq!(traces[0].seed, seed);
    assert_eq!(traces[0].actions, ["E".repeat(30), "E".repeat(30)]);
    assert_eq!(replay(&traces[0]), Replay::Unfinished);

    server.wait_for_leaderboard(&["1 alice 1000.000 0 0 1", "2 bob 1000.000 0 0 1"]);
}

/// Every applied action is `E` or the sender's next unapplied input, in order.
#[allow(clippy::needless_range_loop)] // p indexes log and sent together
fn inputs_are_applied_in_order(mode: Mode) {
    let server = TestServer::with_max_ticks(mode, 120);
    let mut players = start_game(&server, "alice", "bob");
    let cycles = [['C', 'W', 'L', 'R', 'D'], ['L', 'R', 'W', 'C', 'D']];
    let mut sent: [Vec<char>; 2] = [Vec::new(), Vec::new()];
    let log = play_game(&mut players, |p, k| {
        let c = cycles[p][k as usize % 5];
        sent[p].push(c);
        input(c)
    });

    for p in 0..2 {
        let applied: Vec<char> = log.applied(p).chars().filter(|&c| c != 'E').collect();
        let mut rest = sent[p].iter();
        for c in &applied {
            assert!(
                rest.any(|s| s == c),
                "player {p}: applied {applied:?} is not a subsequence of sent {:?}",
                sent[p]
            );
        }
        assert!(
            applied.len() * 2 >= log.frames[p].len(),
            "player {p}: most inputs should land on localhost ({} of {})",
            applied.len(),
            log.frames[p].len()
        );
    }
    let traces = server.wait_for_traces(1);
    assert_eq!(traces[0].actions, [log.applied(0), log.applied(1)]);
}

fn extra_inputs_in_a_tick_are_discarded(mode: Mode) {
    let server = TestServer::with_max_ticks(mode, 30);
    let mut players = start_game(&server, "alice", "bob");
    let log = play_game(&mut players, |p, k| {
        (p == 0 && k == 5).then(|| b"INPUT L\nINPUT R\nINPUT H\n".to_vec())
    });
    let applied = log.applied(0);
    assert_eq!(applied.matches('L').count(), 1, "{applied}");
    assert!(!applied.contains('R') && !applied.contains('H'), "{applied}");
    assert!(applied[..5].chars().all(|c| c == 'E'), "{applied}");
}

fn malformed_input_in_game_is_ignored(mode: Mode) {
    let server = TestServer::with_max_ticks(mode, 30);
    let mut players = start_game(&server, "alice", "bob");
    let mut junk = b"INPUT L\nINPUT X\nINPUT\nGARBAGE\nLEADERBOARD\nREGISTER zed\n".to_vec();
    junk.extend_from_slice(b"MATCHMAKE alice\n\xff\xfe\n");
    // play_game fails on any ERR or LEADERBOARD reply.
    let log = play_game(&mut players, |p, k| (p == 0 && k == 5).then(|| junk.clone()));
    let applied = log.applied(0);
    assert_eq!(applied.matches('L').count(), 1, "the slot keeps L: {applied}");
    assert_eq!(applied.chars().filter(|&c| c != 'E').count(), 1, "{applied}");
    assert_eq!(log.outcomes, ["DRAW", "DRAW"], "the game kept going");
    // REGISTER zed was ignored, not executed.
    assert_eq!(server.leaderboard().len(), 2);
}

fn top_out_loses_and_updates_leaderboard(mode: Mode) {
    let server = TestServer::start(mode);
    let mut players = start_game(&server, "loser", "winner");
    let names = [players[0].name.clone(), players[1].name.clone()];
    let log = play_game(&mut players, |p, _| (names[p] == "loser").then_some(input('H')).flatten());

    let loser = names.iter().position(|n| n == "loser").unwrap();
    assert_eq!(log.outcomes[loser], "LOSS");
    assert_eq!(log.outcomes[1 - loser], "WIN");
    assert!(log.frames[0].len() < 600, "ended by top-out, not max ticks");

    let traces = server.wait_for_traces(1);
    assert_eq!(traces[0].actions, [log.applied(0), log.applied(1)]);
    match replay(&traces[0]) {
        Replay::EndedOnLastTick { topped_out } => {
            assert_eq!(outcomes_from_top_out(topped_out), [&*log.outcomes[0], &*log.outcomes[1]]);
        }
        Replay::Unfinished => panic!("the trace must end on the topping-out tick"),
    }

    server.wait_for_leaderboard(&["1 winner 1016.000 1 0 0", "2 loser 984.000 0 1 0"]);
}

fn disconnect_mid_game_loses(mode: Mode) {
    let server = TestServer::start(mode);
    let [p0, p1] = start_game(&server, "quitter", "stayer");
    let (quitter, mut stayer) = if p0.name == "quitter" { (p0, p1) } else { (p1, p0) };
    let stayer_id = stayer.id;

    // The stayer sees a few frames, then the quitter vanishes.
    let mut frames = Vec::new();
    while frames.len() < 10 {
        let line = stayer.conn.recv();
        frames.push(parse_frame(&line).unwrap_or_else(|| panic!("expected FRAME, got {line:?}")));
    }
    quitter.conn.close();

    let outcome = loop {
        let line = stayer.conn.recv();
        match parse_frame(&line) {
            Some(frame) => frames.push(frame),
            None => break line,
        }
    };
    assert_eq!(outcome, "GAMEOVER WIN");
    support::assert_consecutive(&frames);

    let traces = server.wait_for_traces(1);
    let trace = &traces[0];
    assert_eq!(trace.seed, stayer.seed);
    assert_eq!(
        trace.len(),
        frames.len(),
        "the trace ends at the last completed tick, which the stayer saw"
    );
    let applied: String = frames.iter().map(|f| f.actions[stayer_id]).collect();
    assert_eq!(trace.actions[stayer_id], applied);
    assert_eq!(replay(trace), Replay::Unfinished);

    server.wait_for_leaderboard(&["1 stayer 1016.000 1 0 0", "2 quitter 984.000 0 1 0"]);
}

fn disconnect_while_queued_leaves_the_queue(mode: Mode) {
    let server = TestServer::start(mode);
    let mut ghost = server.connect();
    ghost.register("ghost");
    ghost.matchmake("ghost");
    ghost.close();
    thread::sleep(SHORT);

    let [a, b] = start_game(&server, "alice", "bob");
    assert_eq!(a.seed, b.seed, "alice and bob were paired with each other");

    // ghost is no longer queued, so it can queue again.
    let mut again = server.connect();
    again.send("MATCHMAKE ghost");
    again.expect("QUEUING");
}

fn silent_and_partial_clients_do_not_stall_games(mode: Mode) {
    let server = TestServer::with_max_ticks(mode, 60);
    let _silent: Vec<Conn> = (0..5).map(|_| server.connect()).collect();
    let mut partial = server.connect();
    partial.send_raw(b"REGISTER par");
    let mut half_queued = server.connect();
    half_queued.register("half");
    half_queued.send_raw(b"MATCHMAKE ha");

    let started = Instant::now();
    let mut players = start_game(&server, "alice", "bob");
    let log = play_game(&mut players, |_, _| None);
    assert_eq!(log.outcomes, ["DRAW", "DRAW"]);
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "a 60-tick game took {:?}",
        started.elapsed()
    );

    // The partial lines were buffered, not lost.
    partial.send("tial");
    partial.expect("OK");
    half_queued.send("lf");
    half_queued.expect("QUEUING");
}

fn same_connection_can_play_again(mode: Mode) {
    let server = TestServer::with_max_ticks(mode, 20);
    let mut players = start_game(&server, "alice", "bob");
    let first = play_game(&mut players, |_, _| None);
    assert_eq!(first.outcomes, ["DRAW", "DRAW"]);

    for p in &mut players {
        p.conn.matchmake(&p.name.clone());
    }
    let mut ids = Vec::new();
    for p in &mut players {
        let (id, seed) = p.conn.await_game_start();
        p.id = id;
        p.seed = seed;
        ids.push(id);
    }
    ids.sort();
    assert_eq!(ids, [0, 1]);
    if players[0].id == 1 {
        players.swap(0, 1);
    }
    let second = play_game(&mut players, |_, _| None);
    assert_eq!(second.outcomes, ["DRAW", "DRAW"]);
    assert_eq!(server.wait_for_traces(2).len(), 2);
    server.wait_for_leaderboard(&["1 alice 1000.000 0 0 2", "2 bob 1000.000 0 0 2"]);
}

fn leaderboard_survives_restart(mode: Mode) {
    let mut server = TestServer::start(mode);
    server.connect().register("carol");
    let mut players = start_game(&server, "loser", "winner");
    let names = [players[0].name.clone(), players[1].name.clone()];
    play_game(&mut players, |p, _| (names[p] == "loser").then_some(input('H')).flatten());
    let expected = [
        "1 winner 1016.000 1 0 0",
        "2 carol 1000.000 0 0 0",
        "3 loser 984.000 0 1 0",
    ];
    server.wait_for_leaderboard(&expected);
    drop(players);

    server.restart(); // SIGKILL: the leaderboard must already be on disk
    assert_eq!(server.leaderboard(), expected);
    let mut c = server.connect();
    c.send("REGISTER carol");
    c.expect("ERR");
    c.register("dave");
}

// ---- Trace and tick-stats files -------------------------------------------------------------

fn trace_and_tick_stats_share_a_game_id(mode: Mode) {
    let server = TestServer::with_max_ticks(mode, 20);
    for round in 0..2 {
        let mut players = start_game(&server, &format!("a{round}"), &format!("b{round}"));
        play_game(&mut players, |_, _| None);
    }
    let traces = server.wait_for_traces(2);
    let stats = server.wait_for_tick_stats(2);
    let mut trace_names: Vec<String> = traces
        .iter()
        .map(|t| t.path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    trace_names.sort();
    let stat_names: Vec<String> = stats.keys().cloned().collect();
    assert_eq!(trace_names.len(), 2, "one trace per game, with unique names");
    assert_eq!(trace_names, stat_names, "<game-id>.txt in both directories");
    assert!(trace_names.iter().all(|n| n.ends_with(".txt")));
}

fn tick_stats_format(mode: Mode) {
    let server = TestServer::with_max_ticks(mode, 60);
    let mut players = start_game(&server, "alice", "bob");
    play_game(&mut players, |_, _| None);
    let stats = server.wait_for_tick_stats(1);
    let text = stats.values().next().unwrap();

    let rows: Vec<(u64, i64, i64)> = text
        .lines()
        .map(|line| {
            let parts: Vec<&str> = line.split(' ').collect();
            assert_eq!(parts.len(), 3, "`<k> <interval> <lateness>`: {line:?}");
            (
                parts[0].parse().unwrap(),
                parts[1].parse().unwrap(),
                parts[2].parse().unwrap(),
            )
        })
        .collect();
    assert_eq!(rows.len(), 59, "one line per tick k >= 1");
    for (i, &(k, interval, _)) in rows.iter().enumerate() {
        assert_eq!(k, i as u64 + 1);
        assert!(interval > 0, "tick {k}: interval {interval}");
    }
    // Loose: this runs alongside other tests. See tick_timing.rs for a strict check.
    let mean = rows.iter().map(|r| r.1).sum::<i64>() / rows.len() as i64;
    assert!((10_000..=30_000).contains(&mean), "mean interval {mean} µs");
}
