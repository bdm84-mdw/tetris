//! Registered bots, their records and Elo ratings.

use std::collections::BTreeMap;

use crate::protocol::{LeaderboardRow, Outcome, ServerMessage, valid_username};

pub const INITIAL_ELO: f64 = 1000.0;
pub const K_FACTOR: f64 = 32.0;

/// Probability-like expected score of a player rated `elo_a` against one
/// rated `elo_b`.
pub fn expected_score(elo_a: f64, elo_b: f64) -> f64 {
    1.0 / (1.0 + 10f64.powf((elo_b - elo_a) / 400.0))
}

/// Both new ratings after a game in which `a` got `outcome_for_a`.
pub fn updated_ratings(elo_a: f64, elo_b: f64, outcome_for_a: Outcome) -> (f64, f64) {
    let score_a = match outcome_for_a {
        Outcome::Win => 1.0,
        Outcome::Draw => 0.5,
        Outcome::Loss => 0.0,
    };
    // b's change is the negation of a's, so the update is exactly zero-sum.
    let delta = K_FACTOR * (score_a - expected_score(elo_a, elo_b));
    (elo_a + delta, elo_b - delta)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stats {
    pub elo: f64,
    pub wins: u64,
    pub losses: u64,
    pub draws: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Leaderboard {
    bots: BTreeMap<String, Stats>,
}

impl Leaderboard {
    pub fn new() -> Leaderboard {
        Leaderboard::default()
    }

    /// False if the name is invalid or already registered.
    pub fn register(&mut self, username: &str) -> bool {
        if !valid_username(username) || self.contains(username) {
            return false;
        }
        let stats = Stats {
            elo: INITIAL_ELO,
            wins: 0,
            losses: 0,
            draws: 0,
        };
        self.bots.insert(username.to_string(), stats);
        true
    }

    pub fn contains(&self, username: &str) -> bool {
        self.bots.contains_key(username)
    }

    pub fn stats(&self, username: &str) -> Option<&Stats> {
        self.bots.get(username)
    }

    pub fn len(&self) -> usize {
        self.bots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Updates both players' records and ratings together.
    pub fn record_game(&mut self, p0: &str, p1: &str, outcome_for_p0: Outcome) {
        let (Some(a), Some(b)) = (self.bots.get(p0), self.bots.get(p1)) else {
            return;
        };
        let (elo0, elo1) = updated_ratings(a.elo, b.elo, outcome_for_p0);
        for (name, elo, outcome) in [
            (p0, elo0, outcome_for_p0),
            (p1, elo1, outcome_for_p0.opposite()),
        ] {
            let stats = self.bots.get_mut(name).unwrap();
            stats.elo = elo;
            match outcome {
                Outcome::Win => stats.wins += 1,
                Outcome::Loss => stats.losses += 1,
                Outcome::Draw => stats.draws += 1,
            }
        }
    }

    /// Highest Elo first; equal Elo by username in byte order. Ranks are
    /// 1..=n with no gaps.
    pub fn rows(&self) -> Vec<LeaderboardRow> {
        // The map is already in username order, and the sort is stable.
        let mut bots: Vec<(&String, &Stats)> = self.bots.iter().collect();
        bots.sort_by(|a, b| b.1.elo.total_cmp(&a.1.elo));
        bots.into_iter()
            .enumerate()
            .map(|(i, (name, s))| LeaderboardRow {
                rank: i + 1,
                username: name.clone(),
                elo: s.elo,
                wins: s.wins,
                losses: s.losses,
                draws: s.draws,
            })
            .collect()
    }

    /// The whole `LEADERBOARD` reply: header line, then one line per row.
    pub fn render(&self) -> String {
        let mut out = ServerMessage::LeaderboardHeader(self.len()).encode();
        for row in self.rows() {
            out += &ServerMessage::LeaderboardRow(row).encode();
        }
        out
    }
}
