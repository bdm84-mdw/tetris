//! The 40-line requirement is checked by `#[ignore]`d tests:
//!
//! cargo test --release --test bot_single_player -- --ignored --nocapture

mod common;


use common::bag_game;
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
