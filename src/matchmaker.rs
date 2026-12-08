//! Pairs queued bots. Close ratings are preferred; the acceptable gap widens
//! the longer a bot waits, so nobody waits forever.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Once both bots have waited this long, any two may be paired.
pub const PAIR_ANYONE_AFTER: Duration = Duration::from_secs(30);

/// The gap accepted immediately, and how fast it widens.
const BASE_GAP: f64 = 25.0;
const GAP_PER_SEC: f64 = 25.0;

#[derive(Debug, Default)]
pub struct Matchmaker {
    queue: HashMap<String, (f64, Instant)>,
    fifo: bool,
}

impl Matchmaker {
    pub fn new() -> Matchmaker {
        Matchmaker::default()
    }

    /// The baseline for experiments: pairs in arrival order, ignoring Elo.
    pub fn fifo() -> Matchmaker {
        Matchmaker {
            fifo: true,
            ..Matchmaker::default()
        }
    }

    /// False if `username` is already queued.
    pub fn enqueue(&mut self, username: &str, elo: f64, now: Instant) -> bool {
        if self.contains(username) {
            return false;
        }
        self.queue.insert(username.to_string(), (elo, now));
        true
    }

    /// False if `username` wasn't queued.
    pub fn remove(&mut self, username: &str) -> bool {
        self.queue.remove(username).is_some()
    }

    pub fn contains(&self, username: &str) -> bool {
        self.queue.contains_key(username)
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Removes and returns every pair that should start now. Bots are sorted
    /// by rating and neighbours are paired if the gap is within what the
    /// longer-waiting of the two accepts.
    pub fn pair(&mut self, now: Instant) -> Vec<(String, String)> {
        let mut sorted: Vec<(&String, f64, Instant)> = self
            .queue
            .iter()
            .map(|(name, &(elo, since))| (name, elo, since))
            .collect();
        if self.fifo {
            sorted.sort_by_key(|&(name, _, since)| (since, name));
        } else {
            sorted.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(b.0)));
        }

        let mut pairs = Vec::new();
        let mut i = 0;
        while i + 1 < sorted.len() {
            let (a, elo_a, since_a) = sorted[i];
            let (b, elo_b, since_b) = sorted[i + 1];
            let waited = now.saturating_duration_since(since_a.min(since_b));
            if self.fifo || (elo_b - elo_a).abs() <= accepted_gap(waited) {
                pairs.push((a.clone(), b.clone()));
                i += 2;
            } else {
                i += 1;
            }
        }
        for (a, b) in &pairs {
            self.queue.remove(a);
            self.queue.remove(b);
        }
        pairs
    }
}

fn accepted_gap(waited: Duration) -> f64 {
    if waited >= PAIR_ANYONE_AFTER {
        f64::INFINITY
    } else {
        BASE_GAP + GAP_PER_SEC * waited.as_secs_f64()
    }
}
