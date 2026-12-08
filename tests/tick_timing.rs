//! Strict tick timing. Timing on a busy machine is noisy, so these are
//! ignored by default; run them on an otherwise idle machine:
//!
//! cargo test --release --test tick_timing -- --ignored --test-threads=1

mod support;

use support::{Mode, TestServer, play_game, start_game};

fn parse(text: &str) -> Vec<(i64, i64)> {
    text.lines()
        .map(|line| {
            let parts: Vec<i64> = line.split(' ').map(|p| p.parse().unwrap()).collect();
            (parts[1], parts[2])
        })
        .collect()
}

/// A few games at 60 Hz: intervals within 2 ms of 16 667 µs on average and
/// no accumulating drift.
fn holds_sixty_hertz(mode: Mode) {
    let server = TestServer::with_max_ticks(mode, 600);
    let handles: Vec<_> = (0..4)
        .map(|g| {
            let mut players = start_game(&server, &format!("a{g}"), &format!("b{g}"));
            std::thread::spawn(move || play_game(&mut players, |_, _| None))
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    for (name, text) in server.wait_for_tick_stats(4) {
        let rows = parse(&text);
        assert_eq!(rows.len(), 599);
        let mean = rows.iter().map(|r| r.0).sum::<i64>() / rows.len() as i64;
        assert!((16_000..=17_300).contains(&mean), "{name}: mean interval {mean} µs");
        let worst_late = rows.iter().map(|r| r.1).max().unwrap();
        assert!(worst_late < 5_000, "{name}: a tick fired {worst_late} µs late");
        let last_late = rows.last().unwrap().1;
        assert!(last_late.abs() < 2_000, "{name}: drifted {last_late} µs over 10 s");
    }
}

for_each_mode!(#[ignore = "timing-sensitive; run on an idle machine"] holds_sixty_hertz);
