//! Two-player matches with garbage (Part 3). Each tick:
//!
//! 1. Both players step; both frames run even if one tops out.
//! 2. A top-out from a player's own lock ends the match; no garbage moves.
//! 3. Each player sends `max(lines - 1, 0)`, first cancelling their own queue
//!    (oldest first, excluding this tick's sends); the rest goes to the
//!    opponent with timer `garbage_queue_time`.
//! 4. A player who locked this tick receives every block at timer 0. Each
//!    block's hole is drawn from the receiver's RNG only when applied.
//! 5. Timers tick down and wait at 0 for the next lock.
//!
//! Garbage lands after line clears and before the next piece spawns.

use std::fmt;

use rand::{Rng, SeedableRng};
use rand_xoshiro::Xoshiro128PlusPlus;

use crate::game::{Game, StepResult};
use crate::input::Action;
use crate::randomizer::seven_bag;
use crate::resources::Resources;

/// The hole isn't stored: it's drawn when applied, so cancelled blocks never
/// consume an RNG value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GarbageBlock {
    pub rows: usize,
    pub timer: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GarbageQueue {
    blocks: Vec<GarbageBlock>,
}

impl GarbageQueue {
    pub fn new() -> GarbageQueue {
        GarbageQueue::default()
    }

    pub fn push(&mut self, rows: usize, timer: u32) {
        if rows > 0 {
            self.blocks.push(GarbageBlock { rows, timer });
        }
    }

    pub fn blocks(&self) -> &[GarbageBlock] {
        &self.blocks
    }

    pub fn total_rows(&self) -> usize {
        self.blocks.iter().map(|b| b.rows).sum()
    }

    /// A partly cancelled block keeps its timer. Returns the rows removed.
    pub fn cancel(&mut self, rows: usize) -> usize {
        let mut left = rows;
        while left > 0 {
            let Some(oldest) = self.blocks.first_mut() else {
                break;
            };
            let taken = left.min(oldest.rows);
            oldest.rows -= taken;
            left -= taken;
            if oldest.rows == 0 {
                self.blocks.remove(0);
            }
        }
        rows - left
    }

    /// Ready blocks are always a prefix: timers never increase along the queue.
    pub fn take_ready(&mut self) -> Vec<usize> {
        let ready = self.blocks.iter().take_while(|b| b.timer == 0).count();
        self.blocks.drain(..ready).map(|b| b.rows).collect()
    }

    pub fn tick(&mut self) {
        for block in &mut self.blocks {
            block.timer = block.timer.saturating_sub(1);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Exchange {
    pub sent: [usize; 2],
    pub cancelled: [usize; 2],
}

/// Cancels for both players before sending, so nobody cancels garbage that
/// arrived this same tick.
pub fn exchange(
    queues: &mut [GarbageQueue; 2],
    lines_cleared: [usize; 2],
    queue_time: u32,
) -> Exchange {
    let mut result = Exchange::default();
    for player in 0..2 {
        let to_send = lines_cleared[player].saturating_sub(1);
        result.cancelled[player] = queues[player].cancel(to_send);
        result.sent[player] = to_send - result.cancelled[player];
    }
    for player in 0..2 {
        queues[1 - player].push(result.sent[player], queue_time);
    }
    result
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TickResult {
    pub steps: [StepResult; 2],
    pub exchange: Exchange,
    pub applied: [usize; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputLengthMismatch {
    pub p1: usize,
    pub p2: usize,
}

impl fmt::Display for InputLengthMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "player 1 has {} inputs but player 2 has {}; the input lengths must match",
            self.p1, self.p2
        )
    }
}

impl std::error::Error for InputLengthMismatch {}

pub struct Match {
    games: [Game; 2],
    queues: [GarbageQueue; 2],
    rngs: [Xoshiro128PlusPlus; 2],
    queue_time: u32,
    width: usize,
    over: bool,
}

impl Match {
    pub fn new(resources: Resources) -> Match {
        let seed = resources.config.random_seed;
        let games = [
            Game::new(resources.clone(), Box::new(seven_bag(seed))),
            Game::new(resources.clone(), Box::new(seven_bag(seed))),
        ];
        Match::from_games(resources, games)
    }

    pub fn from_games(resources: Resources, mut games: [Game; 2]) -> Match {
        for game in &mut games {
            game.defer_spawns();
        }
        let seed = resources.config.random_seed;
        let over = games.iter().any(Game::is_topped_out);
        Match {
            games,
            queues: [GarbageQueue::new(), GarbageQueue::new()],
            rngs: [
                Xoshiro128PlusPlus::from_seed(seed),
                Xoshiro128PlusPlus::from_seed(seed),
            ],
            queue_time: resources.config.garbage_queue_time,
            width: resources.config.width,
            over,
        }
    }

    pub fn step(&mut self, actions: [Action; 2]) -> TickResult {
        let mut result = TickResult::default();
        if self.over {
            return result;
        }

        for (player, action) in actions.into_iter().enumerate() {
            result.steps[player] = self.games[player].step(action);
        }

        if result.steps.iter().any(|s| s.topped_out) {
            self.finish_tick();
            return result;
        }

        let lines = result.steps.map(|s| s.lines_cleared);
        result.exchange = exchange(&mut self.queues, lines, self.queue_time);

        for player in 0..2 {
            if !result.steps[player].locked {
                continue;
            }
            for rows in self.queues[player].take_ready() {
                let hole = self.rngs[player].next_u32() as usize % self.width;
                self.games[player].add_garbage(rows, hole);
                result.applied[player] += rows;
            }
        }

        for queue in &mut self.queues {
            queue.tick();
        }
        self.finish_tick();
        result
    }

    fn finish_tick(&mut self) {
        for game in &mut self.games {
            game.spawn_next();
        }
        self.over = self.games.iter().any(Game::is_topped_out);
    }

    pub fn run(&mut self, p1: &[Action], p2: &[Action]) -> Result<(), InputLengthMismatch> {
        if p1.len() != p2.len() {
            return Err(InputLengthMismatch {
                p1: p1.len(),
                p2: p2.len(),
            });
        }
        for (&a, &b) in p1.iter().zip(p2) {
            if self.over {
                break;
            }
            self.step([a, b]);
        }
        Ok(())
    }

    pub fn game(&self, player: usize) -> &Game {
        &self.games[player]
    }

    pub fn game_mut(&mut self, player: usize) -> &mut Game {
        &mut self.games[player]
    }

    pub fn garbage(&self, player: usize) -> &GarbageQueue {
        &self.queues[player]
    }

    pub fn is_over(&self) -> bool {
        self.over
    }

    /// Garbage pushed above the printed rows is not shown
    pub fn render(&self) -> String {
        let left = self.games[0].render();
        let right = self.games[1].render();
        let mut out = String::with_capacity(left.len() * 2 + 4 * 22);
        for (l, r) in left.lines().zip(right.lines()) {
            out.push_str(l);
            out.push_str("    ");
            out.push_str(r);
            out.push('\n');
        }
        out
    }
}
