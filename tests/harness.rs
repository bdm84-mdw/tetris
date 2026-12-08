mod common;

use std::path::Path;
use std::sync::{Arc, Mutex};

use common::{resources_with_seed, seeds};
use tetris_p6::bot::{MultiPlayerBot, TetrisAction};
use tetris_p6::harness::{MatchRun, run_bots, run_named_bots};
use tetris_p6::multiplayer::Match;
use tetris_p6::resources::Resources;
use tetris_p6::testing::load_resources;

const MAX_TICKS: usize = 20_000;

fn replay(resources: Resources, run: &MatchRun) -> Match {
    let mut m = Match::new(resources);
    m.run(&run.traces[0], &run.traces[1]).expect("traces of different lengths");
    m
}

fn check_run(resources: Resources, run: &MatchRun, max_ticks: usize) {
    assert_eq!(run.traces[0].len(), run.ticks);
    assert_eq!(run.traces[1].len(), run.ticks);
    assert!(run.ticks <= max_ticks);
    let m = replay(resources, run);
    assert_eq!(m.render(), run.render, "replaying the traces gives a different result");
    assert_eq!(
        [m.game(0).is_topped_out(), m.game(1).is_topped_out()],
        run.topped_out
    );
    if run.ticks < max_ticks {
        assert!(run.topped_out.contains(&true), "stopped early with nobody topped out");
    }
}

#[test]
fn the_match_stops_on_the_tick_someone_tops_out() {
    let run = run_named_bots(load_resources(), "bad-bot", "bad-bot", MAX_TICKS).unwrap();
    check_run(load_resources(), &run, MAX_TICKS);
    // Identical bots and boards: both top out on the same tick (both
    // frames of a tick count, even the one where the game ends).
    assert_eq!(run.topped_out, [true, true]);
    let mut m = Match::new(load_resources());
    m.run(&run.traces[0][..run.ticks - 1], &run.traces[1][..run.ticks - 1]).unwrap();
    assert!(!m.is_over());
}

#[test]
fn good_bot_beats_bad_bot() {
    let mut losses = Vec::new();
    for seed in seeds(5) {
        for good_is_p1 in [true, false] {
            let (p1, p2) = if good_is_p1 { ("good-bot", "bad-bot") } else { ("bad-bot", "good-bot") };
            let run = run_named_bots(resources_with_seed(seed), p1, p2, MAX_TICKS).unwrap();
            check_run(resources_with_seed(seed), &run, MAX_TICKS);
            let good = if good_is_p1 { 0 } else { 1 };
            if run.topped_out[good] || !run.topped_out[1 - good] {
                losses.push(format!("seed {seed:?}, good-bot as player {}: {:?}", good + 1, run.topped_out));
            }
        }
    }
    assert!(losses.is_empty(), "good-bot did not win:\n{}", losses.join("\n"));
}

/// Always plays `action` and records what `update_with` receives.
struct Probe {
    action: TetrisAction,
    seen: Arc<Mutex<Vec<Vec<TetrisAction>>>>,
}

impl Probe {
    fn playing(action: TetrisAction) -> Probe {
        Probe { action, seen: Arc::default() }
    }
}

impl MultiPlayerBot for Probe {
    fn new(_config: &Path) -> Self {
        Probe::playing(TetrisAction::E)
    }

    fn get_move(&self) -> TetrisAction {
        self.action
    }

    fn update_with(&mut self, p_actions: &[TetrisAction]) {
        self.seen.lock().unwrap().push(p_actions.to_vec());
    }
}

/// Each bot gets its own action as `p_actions[0]`, whichever player it is.
#[test]
fn bots_get_their_own_action_first() {
    let (p1, p2) = (Probe::playing(TetrisAction::L), Probe::playing(TetrisAction::R));
    let (seen1, seen2) = (Arc::clone(&p1.seen), Arc::clone(&p2.seen));
    let run = run_bots(load_resources(), p1, p2, 30);
    assert_eq!(run.ticks, 30);
    let seen1 = seen1.lock().unwrap();
    let seen2 = seen2.lock().unwrap();
    assert_eq!(seen1.len(), run.ticks, "player 1 not updated every tick");
    assert_eq!(seen2.len(), run.ticks, "player 2 not updated every tick");
    use TetrisAction::{L, R};
    assert!(seen1.iter().all(|a| a == &[L, R]), "player 1 saw {seen1:?}");
    assert!(seen2.iter().all(|a| a == &[R, L]), "player 2 saw {seen2:?}");
}
