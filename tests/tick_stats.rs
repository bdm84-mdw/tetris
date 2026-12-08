//! `--tick-stats` lines, from synthetic timestamps.

use std::time::{Duration, Instant};

use tetris_p6::tick_stats::{TICK_PERIOD, TickStats};

#[test]
fn period_is_a_sixtieth_of_a_second() {
    assert_eq!(TICK_PERIOD.as_nanos(), 16_666_666);
}

#[test]
fn fewer_than_two_ticks_have_no_lines() {
    let t0 = Instant::now();
    let mut stats = TickStats::new(Duration::from_millis(10), 4);
    assert!(stats.is_empty());
    assert_eq!(stats.render(), "");
    stats.record(t0);
    assert_eq!(stats.len(), 1);
    assert_eq!(stats.render(), "");
}

#[test]
fn intervals_and_lateness() {
    let t0 = Instant::now();
    let ms = Duration::from_millis;
    let mut stats = TickStats::new(ms(10), 8);
    for offset in [0, 10, 25, 29, 40] {
        stats.record(t0 + ms(offset));
    }
    assert_eq!(
        stats.render(),
        "1 10000 0\n\
         2 15000 5000\n\
         3 4000 -1000\n\
         4 11000 0\n"
    );
}

#[test]
fn microseconds_truncate_toward_zero() {
    let t0 = Instant::now();
    let us = Duration::from_micros;
    let ns = Duration::from_nanos;
    let mut stats = TickStats::new(us(10), 4);
    stats.record(t0);
    stats.record(t0 + us(10) + ns(999)); // interval 10.999 µs, late 0.999 µs
    stats.record(t0 + us(19) + ns(500)); // interval 8.501 µs, early 0.5 µs
    assert_eq!(stats.render(), "1 10 0\n2 8 0\n");
}

#[test]
fn lateness_accumulates_drift() {
    let t0 = Instant::now();
    let ms = Duration::from_millis;
    let mut stats = TickStats::new(ms(10), 8);
    // Every tick 1 ms slow: intervals look fine, lateness keeps growing.
    for k in 0..5 {
        stats.record(t0 + ms(11 * k));
    }
    let lateness: Vec<i64> = stats
        .render()
        .lines()
        .map(|l| l.split(' ').nth(2).unwrap().parse().unwrap())
        .collect();
    assert_eq!(lateness, [1000, 2000, 3000, 4000]);
}
