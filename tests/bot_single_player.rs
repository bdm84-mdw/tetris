//! The 40-line requirement is checked by `#[ignore]`d tests:
//!
//! cargo test --release --test bot_single_player -- --ignored --nocapture

mod common;

use std::time::Instant;

use common::{bag_game, resources_with_seed, seeds};
use tetris_p6::bot::SoloBot;
use tetris_p6::harness::run_single_player;
use tetris_p6::search::SearchConfig;
use tetris_p6::testing::load_resources;

const MAX_FRAMES: usize = 200_000;

fn quick_bot() -> SoloBot {
    SoloBot::with_resources(load_resources(), SearchConfig { depth: 1, threads: 1 })
}

#[test]
fn quick_bot_clears_10_lines_on_the_config_seed() {
    let mut game = bag_game(load_resources());
    let run = run_single_player(&mut quick_bot(), &mut game, 10, MAX_FRAMES);
    assert!(!run.topped_out, "topped out after {} lines", run.lines_cleared);
    assert!(run.lines_cleared >= 10, "only {} lines in {} frames", run.lines_cleared, run.frames);
    assert_eq!(run.frames, run.actions.len());
}

#[test]
#[ignore = "slow in debug; run with --release -- --ignored"]
fn clears_40_lines_on_many_seeds() {
    let mut failures = Vec::new();
    let mut slowest = 0.0f64;
    for seed in seeds(50) {
        let mut game = bag_game(resources_with_seed(seed));
        let start = Instant::now();
        // The bot must be given the same seed as the game it plays.
        let mut bot = SoloBot::with_resources(resources_with_seed(seed), SearchConfig::default());
        let run = run_single_player(&mut bot, &mut game, 40, MAX_FRAMES);
        let secs = start.elapsed().as_secs_f64();
        slowest = slowest.max(secs);
        println!(
            "seed {seed:?}: {} lines, {} frames, {secs:.2}s{}",
            run.lines_cleared,
            run.frames,
            if run.topped_out { ", TOPPED OUT" } else { "" }
        );
        if run.topped_out || run.lines_cleared < 40 {
            failures.push(format!("{seed:?}: {} lines, topped out: {}", run.lines_cleared, run.topped_out));
        }
    }
    println!("slowest run: {slowest:.2}s");
    assert!(failures.is_empty(), "failed seeds:\n{}", failures.join("\n"));
    assert!(slowest < 30.0, "slowest 40-line run took {slowest:.2}s");
}
