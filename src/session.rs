//! One game: the two input slots, the match, and the trace. No I/O and no
//! clock — the server decides when to call [`GameSession::tick`].

use crate::connection::{ConnState, Route, route};
use crate::input::Action;
use crate::multiplayer::Match;
use crate::protocol::{Outcome, ServerMessage, seed_bytes};
use crate::resources::Resources;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameEnd {
    Winner(usize),
    Draw,
}

impl GameEnd {
    pub fn outcome_for(self, player: usize) -> Outcome {
        match self {
            GameEnd::Draw => Outcome::Draw,
            GameEnd::Winner(w) if w == player => Outcome::Win,
            GameEnd::Winner(_) => Outcome::Loss,
        }
    }
}

/// What one tick applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tick {
    pub tick: u64,
    pub actions: [Action; 2],
    /// Set on the game's last tick.
    pub end: Option<GameEnd>,
}

impl Tick {
    /// The `FRAME` both players are sent.
    pub fn frame(&self) -> ServerMessage {
        ServerMessage::Frame {
            tick: self.tick,
            actions: self.actions,
        }
    }
}

pub struct GameSession {
    game: Match,
    seed: u64,
    max_ticks: u64,
    slots: [Option<Action>; 2],
    applied: [Vec<Action>; 2],
    result: Option<GameEnd>,
}

impl GameSession {
    /// Every RNG in the game is seeded from `seed` (see
    /// [`crate::protocol::seed_bytes`]); `resources`' own seed is ignored.
    pub fn new(resources: &Resources, seed: u64, max_ticks: u64) -> GameSession {
        let mut resources = resources.clone();
        resources.config.random_seed = seed_bytes(seed);
        GameSession {
            game: Match::new(resources),
            seed,
            max_ticks,
            slots: [None, None],
            applied: [Vec::new(), Vec::new()],
            result: None,
        }
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Fills `player`'s slot if it is empty; otherwise discards `action`.
    pub fn submit(&mut self, player: usize, action: Action) {
        self.slots[player].get_or_insert(action);
    }

    /// A line from `player` during the game: a valid `INPUT` is submitted,
    /// anything else is ignored.
    pub fn handle_line(&mut self, player: usize, line: &str) {
        if let Route::Input(action) = route(ConnState::Playing, line) {
            self.submit(player, action);
        }
    }

    /// Empties both slots (`E` for an empty one), applies them and advances
    /// one tick. Ends the game on a top-out (both on the same tick is a draw)
    /// or after `max_ticks` ticks (a draw). Must not be called once over.
    pub fn tick(&mut self) -> Tick {
        assert!(!self.is_over(), "tick after the game ended");
        let tick = self.ticks_played();
        let actions = self.slots.map(|slot| slot.unwrap_or(Action::Nothing));
        self.slots = [None, None];
        self.game.step(actions);
        for (applied, action) in self.applied.iter_mut().zip(actions) {
            applied.push(action);
        }
        let topped = [0, 1].map(|p| self.game.game(p).is_topped_out());
        self.result = match topped {
            [true, true] => Some(GameEnd::Draw),
            [true, false] => Some(GameEnd::Winner(1)),
            [false, true] => Some(GameEnd::Winner(0)),
            [false, false] if tick + 1 >= self.max_ticks => Some(GameEnd::Draw),
            [false, false] => None,
        };
        Tick {
            tick,
            actions,
            end: self.result,
        }
    }

    /// `player` disconnected: the opponent wins. The trace keeps only the
    /// ticks already completed. `None` if the game was already over.
    pub fn disconnect(&mut self, player: usize) -> Option<GameEnd> {
        if self.is_over() {
            return None;
        }
        self.result = Some(GameEnd::Winner(1 - player));
        self.result
    }

    pub fn is_over(&self) -> bool {
        self.result.is_some()
    }

    pub fn result(&self) -> Option<GameEnd> {
        self.result
    }

    pub fn ticks_played(&self) -> u64 {
        self.applied[0].len() as u64
    }

    pub fn applied(&self, player: usize) -> &[Action] {
        &self.applied[player]
    }

    /// `<seed>\n<p0 actions>\n<p1 actions>\n`.
    pub fn trace(&self) -> String {
        let [p0, p1] = &self.applied;
        let line = |actions: &[Action]| actions.iter().map(|a| a.to_char()).collect::<String>();
        format!("{}\n{}\n{}\n", self.seed, line(p0), line(p1))
    }

    /// Both boards side by side, as `Match::render` prints them.
    pub fn render(&self) -> String {
        self.game.render()
    }
}
