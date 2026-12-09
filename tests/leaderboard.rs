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

proptest! {
    /// Equal K for both players makes every update zero-sum.
    #[test]
    fn updates_are_zero_sum(a in 0.0..3000.0f64, b in 0.0..3000.0f64, o in 0..3u8) {
        let outcome = [Outcome::Win, Outcome::Loss, Outcome::Draw][o as usize];
        let (a2, b2) = updated_ratings(a, b, outcome);
        prop_assert!((a2 + b2 - (a + b)).abs() < 1e-9);
    }

}

// ---- Registration and records ----------------------------------------------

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

// ---- Ranking and the reply ---------------------------------------------------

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
