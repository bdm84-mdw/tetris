//! Message parsing and formatting, and the seed derivation.

use proptest::prelude::*;
use rand::SeedableRng;

use tetris_p6::input::Action;
use tetris_p6::protocol::{
    Command, LeaderboardRow, MAX_LINE_LEN, Outcome, ServerMessage, seed_bytes, valid_username,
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
fn tolerates_crlf_and_repeated_spaces() {
    assert_eq!(Command::parse("LEADERBOARD\r"), Some(Command::Leaderboard));
    assert_eq!(
        Command::parse("REGISTER  alice\r"),
        Some(Command::Register("alice".into()))
    );
    assert_eq!(
        Command::parse("INPUT   L "),
        Some(Command::Input(Action::Left))
    );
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

#[test]
fn line_limit_fits_the_longest_valid_command() {
    let longest = format!("MATCHMAKE {}", "a".repeat(32));
    assert!(longest.len() <= MAX_LINE_LEN);
}

#[test]
fn encodes_commands() {
    assert_eq!(Command::Register("alice".into()).encode(), "REGISTER alice\n");
    assert_eq!(Command::Leaderboard.encode(), "LEADERBOARD\n");
    assert_eq!(Command::Matchmake("alice".into()).encode(), "MATCHMAKE alice\n");
    assert_eq!(Command::Input(Action::HardDrop).encode(), "INPUT H\n");
}

proptest! {
    #[test]
    fn command_parse_never_panics(line in ".{0,300}") {
        let _ = Command::parse(&line);
    }

    #[test]
    fn command_encode_parse_round_trips(name in "[!-~]{1,32}", c in "[CWLRDHE]") {
        let action = Action::from_char(c.chars().next().unwrap()).unwrap();
        for cmd in [
            Command::Register(name.clone()),
            Command::Matchmake(name.clone()),
            Command::Leaderboard,
            Command::Input(action),
        ] {
            let line = cmd.encode();
            prop_assert!(line.ends_with('\n'));
            prop_assert_eq!(Command::parse(line.trim_end_matches('\n')), Some(cmd));
        }
    }
}

// ---- Usernames --------------------------------------------------------------

#[test]
fn usernames() {
    assert!(valid_username("a"));
    assert!(valid_username(&"z".repeat(32)));
    assert!(valid_username("tetris-bot_101.v2!"));
    assert!(!valid_username(""));
    assert!(!valid_username(&"z".repeat(33)));
    assert!(!valid_username("two words"));
    assert!(!valid_username("tab\there"));
    assert!(!valid_username("b\u{f3}b"));
    assert!(!valid_username("bell\u{7}"));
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

#[test]
fn parses_server_messages() {
    use ServerMessage as M;
    assert_eq!(M::parse("OK"), Some(M::Ok));
    assert_eq!(M::parse("ERR"), Some(M::Err));
    assert_eq!(M::parse("QUEUING"), Some(M::Queuing));
    assert_eq!(
        M::parse("GAME_START 1 18446744073709551615"),
        Some(M::GameStart { player: 1, seed: u64::MAX })
    );
    assert_eq!(
        M::parse("FRAME 2 L E"),
        Some(M::Frame { tick: 2, actions: [Action::Left, Action::Nothing] })
    );
    assert_eq!(M::parse("GAMEOVER LOSS"), Some(M::GameOver(Outcome::Loss)));
    assert_eq!(M::parse("LEADERBOARD 2"), Some(M::LeaderboardHeader(2)));
    assert_eq!(
        M::parse("1 alice 1016.000 1 0 0"),
        Some(M::LeaderboardRow(row(1, "alice", 1016.0, 1, 0, 0)))
    );
    // Another server may format Elo differently, and lines may end in \r.
    assert_eq!(
        M::parse("2 bob 984 0 1 0\r"),
        Some(M::LeaderboardRow(row(2, "bob", 984.0, 0, 1, 0)))
    );
    assert_eq!(
        M::parse("3 carol 1008.3119 0 0 1"),
        Some(M::LeaderboardRow(row(3, "carol", 1008.3119, 0, 0, 1)))
    );
}

#[test]
fn rejects_malformed_server_messages() {
    for line in [
        "",
        "QUEUEING",
        "GAME_START 2 5",
        "GAME_START 0",
        "GAME_START 0 -1",
        "FRAME 0 L",
        "FRAME x L E",
        "FRAME 0 L Q",
        "GAMEOVER",
        "GAMEOVER WON",
        "GAME_OVER WIN",
        "LEADERBOARD",
        "1 alice 1000.000 0 0",
        "1 alice elo 0 0 0",
    ] {
        assert_eq!(ServerMessage::parse(line), None, "{line:?} should be malformed");
    }
}

#[test]
fn outcomes() {
    assert_eq!(Outcome::Win.as_str(), "WIN");
    assert_eq!(Outcome::Loss.as_str(), "LOSS");
    assert_eq!(Outcome::Draw.as_str(), "DRAW");
    assert_eq!(Outcome::Win.opposite(), Outcome::Loss);
    assert_eq!(Outcome::Loss.opposite(), Outcome::Win);
    assert_eq!(Outcome::Draw.opposite(), Outcome::Draw);
}

proptest! {
    #[test]
    fn server_parse_never_panics(line in ".{0,300}") {
        let _ = ServerMessage::parse(&line);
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

#[test]
fn seed_bytes_matches_rand_core_on_edge_cases() {
    for seed in [0, 1, 420, u32::MAX as u64, u64::MAX - 1, u64::MAX] {
        assert_eq!(seed_bytes(seed), SeedBytes::seed_from_u64(seed).0, "seed {seed}");
    }
}

proptest! {
    #[test]
    fn seed_bytes_matches_rand_core(seed in any::<u64>()) {
        prop_assert_eq!(seed_bytes(seed), SeedBytes::seed_from_u64(seed).0);
    }
}

#[test]
fn different_seeds_give_different_bytes() {
    assert_ne!(seed_bytes(1), seed_bytes(2));
}
