//! Tick timestamps for `--tick-stats`. Recording only stores an `Instant`;
//! formatting happens once, after the game.

use std::fmt::Write;
use std::time::{Duration, Instant};

/// 1/60 s.
pub const TICK_PERIOD: Duration = Duration::from_nanos(1_000_000_000 / 60);

pub struct TickStats {
    period: Duration,
    times: Vec<Instant>,
}

impl TickStats {
    /// `capacity` is the most ticks expected, so recording never reallocates.
    pub fn new(period: Duration, capacity: usize) -> TickStats {
        TickStats {
            period,
            times: Vec::with_capacity(capacity),
        }
    }

    /// The time tick `k` woke up, where `k` is the number of earlier calls.
    pub fn record(&mut self, at: Instant) {
        self.times.push(at);
    }

    /// When the next tick is due: `first` for tick 0, then `t_0 + k * period`,
    /// so a late tick doesn't push back the ones after it.
    pub fn next_due(&self, first: Instant) -> Instant {
        match self.times.first() {
            Some(&t0) => t0 + self.period * self.times.len() as u32,
            None => first,
        }
    }

    pub fn len(&self) -> usize {
        self.times.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// One line per tick `k >= 1`: `<k> <interval µs> <lateness µs>`, where
    /// interval = t_k - t_{k-1} and lateness = t_k - (t_0 + k * period).
    /// Lateness may be negative. Microseconds are truncated toward zero.
    pub fn render(&self) -> String {
        let mut out = String::new();
        let Some(&t0) = self.times.first() else {
            return out;
        };
        let period = self.period.as_nanos() as i128;
        for k in 1..self.times.len() {
            let interval = (self.times[k] - self.times[k - 1]).as_micros();
            let since_start = (self.times[k] - t0).as_nanos() as i128;
            let lateness = (since_start - k as i128 * period) / 1000;
            writeln!(out, "{k} {interval} {lateness}").unwrap();
        }
        out
    }
}
