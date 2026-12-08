//! Two-bot runs play one tick at a time on this thread: ask both bots for a
//! move, step the match, then tell each bot what happened, with its own
//! action first. Ticks last at least [`TICK`] so a bot that searches in the
//! background (`good-bot`) gets real time to think.

use std::fmt;
use std::thread;
use std::time::{Duration, Instant};

use crate::bot::{BadBot, GoodBot, MultiPlayerBot, SinglePlayerBot, TetrisAction};
use crate::game::Game;
use crate::input::Action;
use crate::multiplayer::Match;
use crate::resources::Resources;
use crate::search::SearchConfig;

pub const BOT_NAMES: [&str; 2] = ["good-bot", "bad-bot"];

pub const TICK: Duration = Duration::from_nanos(1_000_000_000 / 60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoloRun {
    pub lines_cleared: usize,
    pub topped_out: bool,
    pub frames: usize,
    pub actions: Vec<Action>,
}

/// No pacing
pub fn run_single_player<B: SinglePlayerBot>(
    bot: &mut B,
    game: &mut Game,
    target_lines: usize,
    max_frames: usize,
) -> SoloRun {
    let mut lines_cleared = 0;
    let mut actions = Vec::new();
    while lines_cleared < target_lines && actions.len() < max_frames && !game.is_topped_out() {
        let choice = bot.get_move();
        let action = Action::from(choice);
        lines_cleared += game.step(action).lines_cleared;
        bot.update_with(choice);
        actions.push(action);
    }
    SoloRun {
        lines_cleared,
        topped_out: game.is_topped_out(),
        frames: actions.len(),
        actions,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchRun {
    pub traces: [Vec<Action>; 2],
    pub render: String,
    pub topped_out: [bool; 2],
    pub ticks: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownBot(pub String);

impl fmt::Display for UnknownBot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown bot {:?} (see --list-bots)", self.0)
    }
}

impl std::error::Error for UnknownBot {}

pub fn run_named_bots(
    resources: Resources,
    bot1: &str,
    bot2: &str,
    max_ticks: usize,
) -> Result<MatchRun, UnknownBot> {
    for name in [bot1, bot2] {
        if !BOT_NAMES.contains(&name) {
            return Err(UnknownBot(name.to_string()));
        }
    }
    // Bots are distinct types, so each pairing is spelled out.
    let good = || GoodBot::with_resources(resources.clone(), SearchConfig::default());
    let bad = || BadBot;
    let res = resources.clone();
    Ok(match (bot1, bot2) {
        ("good-bot", "good-bot") => run_bots(res, good(), good(), max_ticks),
        ("good-bot", _) => run_bots(res, good(), bad(), max_ticks),
        (_, "good-bot") => run_bots(res, bad(), good(), max_ticks),
        _ => run_bots(res, bad(), bad(), max_ticks),
    })
}

pub fn run_bots<A, B>(resources: Resources, mut bot1: A, mut bot2: B, max_ticks: usize) -> MatchRun
where
    A: MultiPlayerBot,
    B: MultiPlayerBot,
{
    let mut m = Match::new(resources);
    let mut traces: [Vec<Action>; 2] = [Vec::new(), Vec::new()];

    let mut deadline = Instant::now();
    while traces[0].len() < max_ticks && !m.is_over() {
        let a1: TetrisAction = bot1.get_move();
        let a2: TetrisAction = bot2.get_move();
        m.step([a1.into(), a2.into()]);
        // Each bot gets its own action first.
        bot1.update_with(&[a1, a2]);
        bot2.update_with(&[a2, a1]);
        traces[0].push(a1.into());
        traces[1].push(a2.into());

        deadline += TICK;
        if let Some(wait) = deadline.checked_duration_since(Instant::now()) {
            thread::sleep(wait);
        }
    }

    MatchRun {
        render: m.render(),
        topped_out: [m.game(0).is_topped_out(), m.game(1).is_topped_out()],
        ticks: traces[0].len(),
        traces,
    }
}
