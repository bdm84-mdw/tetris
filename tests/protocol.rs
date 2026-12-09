//! Message parsing and formatting, and the seed derivation.

use proptest::prelude::*;
use rand::SeedableRng;

use tetris_p6::input::Action;
use tetris_p6::protocol::{
    Command, LeaderboardRow, Outcome, ServerMessage, seed_bytes,
};

// ---- Commands -------------------------------------------------------------

#[test]
fn parses_every_command() {
    assert_eq!(
        Command::parse("REGISTER tetris-bot-101"),
        Some(Command::Register("tetris-bot-101".into()))
    );
    assert_eq!(Command::parse("LEADERBOARD"), Some(Command::Leaderboard));
    assert_eq!(
        Command::parse("MATCHMAKE tetris-bot-101"),
        Some(Command::Matchmake("tetris-bot-101".into()))
    );
    for (c, action) in [
        ('C', Action::RotateClockwise),
        ('W', Action::RotateCounterClockwise),
        ('L', Action::Left),
        ('R', Action::Right),
        ('D', Action::SoftDrop),
        ('H', Action::HardDrop),
        ('E', Action::Nothing),
    ] {
        assert_eq!(
            Command::parse(&format!("INPUT {c}")),
            Some(Command::Input(action))
        );
    }
}

#[test]
fn rejects_malformed_commands() {
    let long_name = "a".repeat(33);
    let malformed = [
        "",
        " ",
        "HELLO",
        "register alice",
        "Register alice",
        "REGISTER",
        "REGISTER alice bob",
        "MATCHMAKE",
        "MATCHMAKE alice bob",
        "LEADERBOARD now",
        "INPUT",
        "INPUT X",
        "INPUT l",
        "INPUT LL",
        "INPUT L R",
        "REGISTERalice",
        "INPUTL",
        &format!("REGISTER {long_name}"),
        "REGISTER b\u{f3}b",
    ];
    for line in malformed {
        assert_eq!(Command::parse(line), None, "{line:?} should be malformed");
    }
}

proptest! {
    #[test]
    fn command_parse_never_panics(line in ".{0,300}") {
        let _ = Command::parse(&line);
    }

}

// ---- Server messages -------------------------------------------------------

fn row(rank: usize, username: &str, elo: f64, wins: u64, losses: u64, draws: u64) -> LeaderboardRow {
    LeaderboardRow {
        rank,
        username: username.into(),
        elo,
        wins,
        losses,
        draws,
    }
}

#[test]
fn encodes_server_messages_exactly() {
    use ServerMessage as M;
    let cases = [
        (M::Ok, "OK\n"),
        (M::Err, "ERR\n"),
        (M::Queuing, "QUEUING\n"),
        (M::GameStart { player: 0, seed: 420 }, "GAME_START 0 420\n"),
        (
            M::GameStart { player: 1, seed: u64::MAX },
            "GAME_START 1 18446744073709551615\n",
        ),
        (
            M::Frame { tick: 0, actions: [Action::Left, Action::HardDrop] },
            "FRAME 0 L H\n",
        ),
        (
            M::Frame { tick: 17999, actions: [Action::Nothing, Action::Nothing] },
            "FRAME 17999 E E\n",
        ),
        (M::GameOver(Outcome::Win), "GAMEOVER WIN\n"),
        (M::GameOver(Outcome::Loss), "GAMEOVER LOSS\n"),
        (M::GameOver(Outcome::Draw), "GAMEOVER DRAW\n"),
        (M::LeaderboardHeader(0), "LEADERBOARD 0\n"),
        (M::LeaderboardHeader(3), "LEADERBOARD 3\n"),
        (M::LeaderboardRow(row(1, "alice", 1000.0, 0, 0, 0)), "1 alice 1000.000 0 0 0\n"),
        (M::LeaderboardRow(row(2, "bob", 1191.68805, 3, 1, 2)), "2 bob 1191.688 3 1 2\n"),
        (M::LeaderboardRow(row(3, "carol", 984.0006, 0, 1, 0)), "3 carol 984.001 0 1 0\n"),
    ];
    for (message, line) in cases {
        assert_eq!(message.encode(), line);
    }
}

// ---- Seed -------------------------------------------------------------------

/// Captures the bytes rand_core's own `seed_from_u64` produces.
struct SeedBytes([u8; 16]);

impl SeedableRng for SeedBytes {
    type Seed = [u8; 16];
    fn from_seed(seed: [u8; 16]) -> SeedBytes {
        SeedBytes(seed)
    }
}

proptest! {
    #[test]
    fn seed_bytes_matches_rand_core(seed in any::<u64>()) {
        prop_assert_eq!(seed_bytes(seed), SeedBytes::seed_from_u64(seed).0);
    }
}
