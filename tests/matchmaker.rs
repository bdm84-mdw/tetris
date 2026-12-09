//! Matchmaking invariants. The algorithm itself is free to change; these hold
//! for any reasonable one.

use std::collections::HashSet;
use std::time::Instant;

use proptest::prelude::*;

use tetris_p6::matchmaker::{Matchmaker, PAIR_ANYONE_AFTER};

fn pair_set(pairs: &[(String, String)]) -> HashSet<(String, String)> {
    pairs
        .iter()
        .map(|(a, b)| {
            if a <= b {
                (a.clone(), b.clone())
            } else {
                (b.clone(), a.clone())
            }
        })
        .collect()
}

fn p(a: &str, b: &str) -> (String, String) {
    (a.to_string(), b.to_string())
}

#[test]
fn removed_bots_are_not_paired() {
    let now = Instant::now();
    let mut mm = Matchmaker::new();
    mm.enqueue("alice", 1000.0, now);
    mm.enqueue("ghost", 1000.0, now);
    mm.remove("ghost");
    mm.enqueue("bob", 1000.0, now);
    assert_eq!(pair_set(&mm.pair(now)), pair_set(&[p("alice", "bob")]));
}

#[test]
fn distant_ratings_wait_but_not_forever() {
    let now = Instant::now();
    let mut mm = Matchmaker::new();
    mm.enqueue("novice", 400.0, now);
    mm.enqueue("expert", 2400.0, now);
    assert!(mm.pair(now).is_empty(), "too far apart to pair at once");
    assert_eq!(
        pair_set(&mm.pair(now + PAIR_ANYONE_AFTER)),
        pair_set(&[p("expert", "novice")])
    );
}

proptest! {
    /// Whatever the ratings, pairs are disjoint, made of queued bots, never a
    /// bot with itself, and everyone is paired once they've waited long enough.
    #[test]
    fn pairs_are_valid_and_complete(elos in prop::collection::vec(0.0..3000.0f64, 0..40)) {
        let now = Instant::now();
        let mut mm = Matchmaker::new();
        let names: Vec<String> = (0..elos.len()).map(|i| format!("bot{i}")).collect();
        for (name, &elo) in names.iter().zip(&elos) {
            mm.enqueue(name, elo, now);
        }

        let mut seen = HashSet::new();
        let mut pairs = mm.pair(now);
        pairs.extend(mm.pair(now + PAIR_ANYONE_AFTER));
        for (a, b) in &pairs {
            prop_assert_ne!(a, b);
            prop_assert!(names.contains(a) && names.contains(b));
            prop_assert!(seen.insert(a.clone()), "{} paired twice", a);
            prop_assert!(seen.insert(b.clone()), "{} paired twice", b);
        }
        prop_assert_eq!(pairs.len(), names.len() / 2);
        prop_assert_eq!(mm.len(), names.len() % 2);
    }
}
