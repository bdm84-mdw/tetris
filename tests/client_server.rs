//! Client against server: the library in every mode, and the
//! `tetris-client` binary as the graders will run it.

mod support;

use std::process::{Command, Output};
use std::thread;

use tetris_p6::testing::resources_dir;

use support::{CLIENT_BIN, Mode, Replay, TestServer, outcomes_from_top_out, replay};

for_each_mode!(
    cli_two_clients_play_a_game,
);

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
