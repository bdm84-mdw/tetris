//! Client against server: the library in every mode, and the
//! `tetris-client` binary as the graders will run it.

mod support;

use std::path::Path;
use std::process::{Command, Output};
use std::thread;

use tetris_p6::bot::{MultiPlayerBot, TetrisAction};
use tetris_p6::client::Client;
use tetris_p6::protocol::Outcome;
use tetris_p6::testing::resources_dir;

use support::{CLIENT_BIN, Mode, Replay, TestServer, outcomes_from_top_out, replay};

for_each_mode!(
    library_plays_and_requeues_on_one_connection,
    cli_register_exit_codes,
    cli_leaderboard_prints_the_reply,
    cli_matchmake_unregistered_fails,
    cli_two_clients_play_a_game,
);

struct FixedBot(TetrisAction);

impl MultiPlayerBot for FixedBot {
    fn new(_: &Path) -> FixedBot {
        FixedBot(TetrisAction::E)
    }
    fn get_move(&self) -> TetrisAction {
        self.0
    }
    fn update_with(&mut self, _: &[TetrisAction]) {}
}

/// Two games in a row per connection. The client sends an INPUT after every
/// frame, so one usually reaches the server after GAMEOVER and gets ERR:
/// the client must cope with that before its next command.
fn library_plays_and_requeues_on_one_connection(mode: Mode) {
    let server = TestServer::with_max_ticks(mode, 600);
    let addr = server.addr_string();
    let handles: Vec<_> = [("dropper", TetrisAction::H), ("idler", TetrisAction::E)]
        .into_iter()
        .map(|(name, action)| {
            let addr = addr.clone();
            thread::spawn(move || {
                let mut client = Client::connect(&addr).unwrap();
                client.register(name).unwrap();
                let mut records = Vec::new();
                for _ in 0..2 {
                    let game = client.matchmake(name).unwrap();
                    let seed = game.seed;
                    let record = game.play(&mut FixedBot(action)).unwrap();
                    records.push((seed, record));
                }
                let rows = client.leaderboard().unwrap();
                (name, records, rows)
            })
        })
        .collect();
    let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();

    let traces = server.wait_for_traces(2);
    for (name, records, _) in &results {
        for (seed, record) in records {
            let expected = if *name == "dropper" { Outcome::Loss } else { Outcome::Win };
            assert_eq!(record.outcome, expected, "{name}");
            let p0: String = record.applied[0].iter().map(|a| a.to_char()).collect();
            let trace = support::Trace::find(&traces, *seed, &p0);
            let p1: String = record.applied[1].iter().map(|a| a.to_char()).collect();
            assert_eq!(trace.actions[1], p1, "{name}: client and trace agree");
        }
    }
    let (_, _, rows) = &results[0];
    assert_eq!(rows.len(), 2);
}

// ---- The binary ------------------------------------------------------------------------

fn client(server: &TestServer, args: &[&str]) -> Output {
    Command::new(CLIENT_BIN)
        .args(["--server", &server.addr_string()])
        .args(args)
        .output()
        .expect("run tetris-client")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn cli_register_exit_codes(mode: Mode) {
    let server = TestServer::start(mode);
    let first = client(&server, &["register", "--username", "alice"]);
    assert!(first.status.success(), "{first:?}");
    let again = client(&server, &["register", "--username", "alice"]);
    assert_eq!(again.status.code(), Some(1), "{again:?}");
}

fn cli_leaderboard_prints_the_reply(mode: Mode) {
    let server = TestServer::start(mode);
    server.connect().register("alice");
    let out = client(&server, &["leaderboard"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(stdout(&out), "LEADERBOARD 1\n1 alice 1000.000 0 0 0\n");
}

fn cli_matchmake_unregistered_fails(mode: Mode) {
    let server = TestServer::start(mode);
    let resources = resources_dir();
    let out = client(
        &server,
        &["matchmake", "--username", "nobody", "--resources", resources.to_str().unwrap()],
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
}

/// Two real bots play a short game; both clients exit cleanly with matching
/// outcomes, and the server's trace replays to the same result.
fn cli_two_clients_play_a_game(mode: Mode) {
    let server = TestServer::with_max_ticks(mode, 300);
    let resources = resources_dir();
    let resources = resources.to_str().unwrap();
    for name in ["alice", "bob"] {
        assert!(client(&server, &["register", "--username", name]).status.success());
    }
    let outputs: Vec<Output> = thread::scope(|s| {
        let handles: Vec<_> = ["alice", "bob"]
            .into_iter()
            .map(|name| {
                let server = &server;
                s.spawn(move || {
                    client(server, &["matchmake", "--username", name, "--resources", resources])
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });

    let mut outcomes = Vec::new();
    for out in &outputs {
        assert!(out.status.success(), "{out:?}");
        let text = stdout(out);
        let last = text.lines().last().unwrap_or_default().to_string();
        assert!(["WIN", "LOSS", "DRAW"].contains(&last.as_str()), "last line {last:?}");
        outcomes.push(last);
    }
    outcomes.sort();
    assert!(
        outcomes == ["DRAW", "DRAW"] || outcomes == ["LOSS", "WIN"],
        "inconsistent outcomes {outcomes:?}"
    );

    let traces = server.wait_for_traces(1);
    match replay(&traces[0]) {
        Replay::Unfinished => {
            assert_eq!(traces[0].len(), 300);
            assert_eq!(outcomes, ["DRAW", "DRAW"]);
        }
        Replay::EndedOnLastTick { topped_out } => {
            let mut expected: Vec<&str> = outcomes_from_top_out(topped_out).to_vec();
            expected.sort();
            assert_eq!(outcomes, expected);
        }
    }
    support::assert_consistent(&server.leaderboard());
}
