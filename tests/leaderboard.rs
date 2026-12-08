//! Elo, ranking and the LEADERBOARD reply.

use proptest::prelude::*;

use tetris_p6::leaderboard::{Leaderboard, Stats, expected_score, updated_ratings};
use tetris_p6::protocol::Outcome;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3
}

// ---- Elo --------------------------------------------------------------------

#[test]
fn expected_scores() {
    assert!(close(expected_score(1000.0, 1000.0), 0.5));
    assert!(close(expected_score(1200.0, 1000.0), 0.759747));
    assert!(close(expected_score(1000.0, 1200.0), 0.240253));
    assert!(close(expected_score(1400.0, 1000.0), 1.0 / 1.1));
}

#[test]
fn equal_ratings() {
    assert_eq!(updated_ratings(1000.0, 1000.0, Outcome::Win), (1016.0, 984.0));
    assert_eq!(updated_ratings(1000.0, 1000.0, Outcome::Loss), (984.0, 1016.0));
    assert_eq!(updated_ratings(1000.0, 1000.0, Outcome::Draw), (1000.0, 1000.0));
}

#[test]
fn draw_against_a_weaker_player_costs_rating() {
    let (a, b) = updated_ratings(1200.0, 1000.0, Outcome::Draw);
    assert!(close(a, 1191.688), "{a}");
    assert!(close(b, 1008.312), "{b}");
}

#[test]
fn upset_win_gains_more() {
    let (a, b) = updated_ratings(1000.0, 1200.0, Outcome::Win);
    assert!(close(a, 1024.312), "{a}");
    assert!(close(b, 1175.688), "{b}");
}

proptest! {
    /// Equal K for both players makes every update zero-sum.
    #[test]
    fn updates_are_zero_sum(a in 0.0..3000.0f64, b in 0.0..3000.0f64, o in 0..3u8) {
        let outcome = [Outcome::Win, Outcome::Loss, Outcome::Draw][o as usize];
        let (a2, b2) = updated_ratings(a, b, outcome);
        prop_assert!((a2 + b2 - (a + b)).abs() < 1e-9);
    }

    #[test]
    fn updates_are_symmetric(a in 0.0..3000.0f64, b in 0.0..3000.0f64, o in 0..3u8) {
        let outcome = [Outcome::Win, Outcome::Loss, Outcome::Draw][o as usize];
        let (a2, b2) = updated_ratings(a, b, outcome);
        let (b3, a3) = updated_ratings(b, a, outcome.opposite());
        prop_assert!(close(a2, a3) && close(b2, b3));
    }

    #[test]
    fn winner_never_loses_rating(a in 0.0..3000.0f64, b in 0.0..3000.0f64) {
        let (a2, b2) = updated_ratings(a, b, Outcome::Win);
        prop_assert!(a2 >= a && b2 <= b);
    }
}

// ---- Registration and records ----------------------------------------------

fn fresh() -> Stats {
    Stats {
        elo: 1000.0,
        wins: 0,
        losses: 0,
        draws: 0,
    }
}

#[test]
fn register() {
    let mut lb = Leaderboard::new();
    assert!(lb.is_empty());
    assert!(lb.register("alice"));
    assert!(!lb.register("alice"), "duplicate");
    assert!(!lb.register(""), "invalid");
    assert!(!lb.register("two words"), "invalid");
    assert!(lb.contains("alice"));
    assert!(!lb.contains("bob"));
    assert_eq!(lb.stats("alice"), Some(&fresh()));
    assert_eq!(lb.len(), 1);
}

#[test]
fn usernames_are_case_sensitive() {
    let mut lb = Leaderboard::new();
    assert!(lb.register("alice"));
    assert!(lb.register("Alice"));
    assert_eq!(lb.len(), 2);
}

#[test]
fn record_game_updates_both_players() {
    let mut lb = Leaderboard::new();
    lb.register("alice");
    lb.register("bob");
    lb.record_game("alice", "bob", Outcome::Win);
    assert_eq!(
        lb.stats("alice"),
        Some(&Stats { elo: 1016.0, wins: 1, losses: 0, draws: 0 })
    );
    assert_eq!(
        lb.stats("bob"),
        Some(&Stats { elo: 984.0, wins: 0, losses: 1, draws: 0 })
    );

    lb.record_game("alice", "bob", Outcome::Draw);
    let alice = lb.stats("alice").unwrap();
    let bob = lb.stats("bob").unwrap();
    assert_eq!((alice.wins, alice.losses, alice.draws), (1, 0, 1));
    assert_eq!((bob.wins, bob.losses, bob.draws), (0, 1, 1));
    assert!(close(alice.elo + bob.elo, 2000.0));
    assert!(alice.elo < 1016.0, "a draw against a weaker player costs rating");
}

#[test]
fn outcome_is_from_player_zeros_view() {
    let mut lb = Leaderboard::new();
    lb.register("alice");
    lb.register("bob");
    lb.record_game("alice", "bob", Outcome::Loss);
    assert_eq!(lb.stats("bob").unwrap().wins, 1);
    assert_eq!(lb.stats("alice").unwrap().losses, 1);
}

// ---- Ranking and the reply ---------------------------------------------------

#[test]
fn empty_reply() {
    assert_eq!(Leaderboard::new().render(), "LEADERBOARD 0\n");
    assert!(Leaderboard::new().rows().is_empty());
}

#[test]
fn reply_is_sorted_by_elo_then_username() {
    let mut lb = Leaderboard::new();
    for name in ["carol", "bob", "alice", "dave"] {
        lb.register(name);
    }
    lb.record_game("alice", "bob", Outcome::Win);
    assert_eq!(
        lb.render(),
        "LEADERBOARD 4\n\
         1 alice 1016.000 1 0 0\n\
         2 carol 1000.000 0 0 0\n\
         3 dave 1000.000 0 0 0\n\
         4 bob 984.000 0 1 0\n"
    );
    let rows = lb.rows();
    assert_eq!(
        rows.iter().map(|r| r.rank).collect::<Vec<_>>(),
        vec![1, 2, 3, 4]
    );
    assert_eq!(rows[0].username, "alice");
}

#[test]
fn ties_use_byte_order() {
    let mut lb = Leaderboard::new();
    for name in ["alice", "Bob", "_x", "9"] {
        lb.register(name);
    }
    let names: Vec<_> = lb.rows().into_iter().map(|r| r.username).collect();
    assert_eq!(names, ["9", "Bob", "_x", "alice"]);
}

#[test]
fn elo_has_three_decimal_places() {
    let mut lb = Leaderboard::new();
    lb.register("a");
    lb.register("b");
    lb.record_game("a", "b", Outcome::Win); // 1016 / 984
    lb.record_game("a", "b", Outcome::Draw); // a loses 1.47...
    let text = lb.render();
    for line in text.lines().skip(1) {
        let elo = line.split(' ').nth(2).unwrap();
        let (_, decimals) = elo.split_once('.').expect("decimal point");
        assert_eq!(decimals.len(), 3, "{line}");
    }
}
