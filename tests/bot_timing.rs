//! The bot must return a move within 1/60 s. Both `get_move` and
//! `update_with` are timed, since the bot does its bookkeeping in
//! `update_with`. Release only:
//!
//! cargo test --release --test bot_timing -- --ignored --nocapture

use std::time::{Duration, Instant};

use tetris_p6::bot::{GoodBot, MultiPlayerBot};
use tetris_p6::input::Action;
use tetris_p6::multiplayer::Match;
use tetris_p6::search::SearchConfig;
use tetris_p6::testing::load_resources;

const FRAME: Duration = Duration::from_nanos(1_000_000_000 / 60);
const BUDGET: Duration = Duration::from_millis(5);
const FRAMES: usize = 900; // 15 seconds

fn good_bot() -> GoodBot {
    GoodBot::with_resources(load_resources(), SearchConfig::default())
}

/// Returns the times of `bot`'s `get_move` and `update_with` calls in a
/// real-time match against another `good-bot`.
fn timed_match(mut bot: GoodBot) -> (Vec<Duration>, Vec<Duration>) {
    let mut opponent = good_bot();
    let mut m = Match::new(load_resources());
    let mut get_times = Vec::with_capacity(FRAMES);
    let mut update_times = Vec::with_capacity(FRAMES);
    let mut next_frame = Instant::now();
    for _ in 0..FRAMES {
        if m.is_over() {
            break;
        }
        let start = Instant::now();
        let a1 = bot.get_move();
        get_times.push(start.elapsed());
        let a2 = opponent.get_move();

        m.step([Action::from(a1), Action::from(a2)]);

        let start = Instant::now();
        bot.update_with(&[a1, a2]);
        update_times.push(start.elapsed());
        opponent.update_with(&[a2, a1]);

        next_frame += FRAME;
        if let Some(wait) = next_frame.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
    }
    (get_times, update_times)
}

fn check(name: &str, mut times: Vec<Duration>) {
    assert!(times.len() > 60, "{name}: the match ended after {} frames", times.len());
    let first = times[0];
    times.sort();
    let max = *times.last().unwrap();
    let p99 = times[times.len() * 99 / 100];
    println!("{name}: {} calls, first {first:?}, p99 {p99:?}, max {max:?}", times.len());
    assert!(max < BUDGET, "{name}: slowest call took {max:?} (budget {BUDGET:?})");
}

#[test]
#[ignore = "real-time; run with --release -- --ignored"]
fn moves_are_fast_with_the_default_config() {
    let (get_times, update_times) = timed_match(good_bot());
    check("get_move", get_times);
    check("update_with", update_times);
}
