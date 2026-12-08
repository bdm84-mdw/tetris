//! Each bot keeps its own copy of the game and advances it in `update_with`,
//! so it always knows the exact board, piece and frame counter. `get_move`
//! takes `&self`, so it only reads the current plan; planning happens in
//! `new` (first piece) and `update_with`.
//!
//! A plan is checked against the bot's game before every action. If the
//! caller plays a different action, or garbage changes the board, the bot
//! replans.
//!
//! `update_with` always receives the bot's own action first: `p_actions[0]`
//! is this bot and `p_actions[1]` the opponent, whichever player it is. The
//! harness reorders the actions for player 2.

use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;

use crate::board::Board;
use crate::game::{ActivePiece, Game};
use crate::input::Action;
use crate::multiplayer::Match;
use crate::randomizer::seven_bag;
use crate::resources::Resources;
use crate::search::{self, Placement, Scoring, SearchConfig};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TetrisAction {
    C,
    W,
    L,
    R,
    D,
    H,
    E,
}

pub trait SinglePlayerBot {
    /// Create a new bot given the path to the resources dir.
    fn new(config: &Path) -> Self;

    /// Gets an action to perform based on the board state. This should be called
    /// every frame.
    fn get_move(&self) -> TetrisAction;

    /// Updates the current bot state assuming the player plays a given action.
    /// If the bot is playing, this will likely be the result of
    /// `bot.get_move()`.
    fn update_with(&mut self, action: TetrisAction);
}

pub use self::SinglePlayerBot as Bot;

pub trait MultiPlayerBot {
    /// Create a new bot given the path to the resources dir.
    fn new(config: &Path) -> Self;

    /// Gets an action to perform based on the board state. This should be called
    /// every frame.
    fn get_move(&self) -> TetrisAction;

    /// Updates the current bot state with the actions both players took this
    /// frame. `p_actions[0]` is this bot's own action and `p_actions[1]` the
    /// opponent's, whichever player the bot is. This should be called every
    /// frame.
    fn update_with(&mut self, p_actions: &[TetrisAction]);
}

impl From<Action> for TetrisAction {
    fn from(action: Action) -> TetrisAction {
        match action {
            Action::RotateClockwise => TetrisAction::C,
            Action::RotateCounterClockwise => TetrisAction::W,
            Action::Left => TetrisAction::L,
            Action::Right => TetrisAction::R,
            Action::SoftDrop => TetrisAction::D,
            Action::HardDrop => TetrisAction::H,
            Action::Nothing => TetrisAction::E,
        }
    }
}

impl From<TetrisAction> for Action {
    fn from(action: TetrisAction) -> Action {
        match action {
            TetrisAction::C => Action::RotateClockwise,
            TetrisAction::W => Action::RotateCounterClockwise,
            TetrisAction::L => Action::Left,
            TetrisAction::R => Action::Right,
            TetrisAction::D => Action::SoftDrop,
            TetrisAction::H => Action::HardDrop,
            TetrisAction::E => Action::Nothing,
        }
    }
}

/// Panics on bad resources: `new` has no way to return an error.
fn load(config: &Path) -> Resources {
    Resources::load(config).unwrap_or_else(|e| {
        panic!("bot cannot load resources from {}: {e}", config.display())
    })
}

struct Plan {
    board: Board,
    placement: Placement,
    next: usize,
}

impl Plan {
    fn new(board: Board, placement: Placement) -> Plan {
        Plan {
            board,
            placement,
            next: 0,
        }
    }

    /// The planned action for this state, or `None` if the plan is used up
    /// or the game isn't where the plan expects.
    fn action_for(&self, board: &Board, piece: ActivePiece) -> Option<Action> {
        let index = self.next;
        let on_track = index < self.placement.actions.len()
            && self.placement.expected[index] == piece
            && &self.board == board;
        on_track.then(|| self.placement.actions[index])
    }
}

fn planned_action(plan: &Option<Plan>, game: &Game) -> Option<Action> {
    let piece = game.current_piece()?;
    plan.as_ref()?.action_for(game.board(), piece)
}

/// Call before stepping `game`: keeps the plan only if `action` is the one it
/// expected next.
fn follow(plan: &mut Option<Plan>, game: &Game, action: Action) {
    if planned_action(plan, game) == Some(action) {
        if let Some(plan) = plan {
            plan.next += 1;
        }
    } else {
        *plan = None;
    }
}

/// Part 2 bot (`MySinglePlayerBot`): plans synchronously
pub struct SoloBot {
    resources: Resources,
    config: SearchConfig,
    game: Game,
    plan: Option<Plan>,
}

impl SoloBot {
    pub fn with_resources(resources: Resources, config: SearchConfig) -> SoloBot {
        let seed = resources.config.random_seed;
        let game = Game::new(resources.clone(), Box::new(seven_bag(seed)));
        let mut bot = SoloBot {
            resources,
            config,
            game,
            plan: None,
        };
        bot.replan();
        bot
    }

    /// The bot's own copy of the game.
    pub fn simulation(&self) -> &Game {
        &self.game
    }

    fn replan(&mut self) {
        if planned_action(&self.plan, &self.game).is_some() {
            return;
        }
        self.plan = self.game.current_piece().and_then(|piece| {
            let board = self.game.board();
            let counter = self.game.frames_since_drop();
            search::plan(&self.resources, board, piece, counter, &self.config, Scoring::Solo)
                .map(|placement| Plan::new(board.clone(), placement))
        });
    }
}

impl SinglePlayerBot for SoloBot {
    fn new(config: &Path) -> Self {
        SoloBot::with_resources(load(config), SearchConfig::default())
    }

    fn get_move(&self) -> TetrisAction {
        if self.game.current_piece().is_none() {
            return TetrisAction::E;
        }
        // No plan means no placement compiles: the piece is stuck, so lock it.
        planned_action(&self.plan, &self.game).map_or(TetrisAction::H, TetrisAction::from)
    }

    fn update_with(&mut self, action: TetrisAction) {
        let action = Action::from(action);
        follow(&mut self.plan, &self.game, action);
        self.game.step(action);
        self.replan();
    }
}

struct Request {
    id: u64,
    board: Board,
    piece: ActivePiece,
    counter: u32,
    incoming_rows: usize,
}

struct Response {
    id: u64,
    board: Board,
    piece: ActivePiece,
    placement: Option<Placement>,
}

/// `good-bot`: `SoloBot`'s search plus garbage-aware scoring.
///
/// Searching runs on a background thread so neither `get_move` nor
/// `update_with` ever waits for it; the bot plays `E` until an answer
/// arrives. Answers are re-compiled from the piece's current position, since
/// it may have fallen while waiting. The worker only handles the newest
/// request.
pub struct GoodBot {
    resources: Resources,
    /// Player 0 is this bot.
    game: Match,
    plan: Option<Plan>,
    /// A state the search found no placement for: the bot hard drops.
    stuck: Option<(Board, ActivePiece)>,
    requests: Sender<Request>,
    responses: Receiver<Response>,
    pending: Option<(u64, Board, ActivePiece)>,
    next_id: u64,
}

impl GoodBot {
    pub fn with_resources(resources: Resources, config: SearchConfig) -> GoodBot {
        let (requests, request_rx) = mpsc::channel::<Request>();
        let (response_tx, responses) = mpsc::channel::<Response>();
        let worker_resources = resources.clone();
        thread::Builder::new()
            .name("good-bot search".to_string())
            .spawn(move || {
                while let Ok(mut request) = request_rx.recv() {
                    // Only the newest request matters.
                    loop {
                        match request_rx.try_recv() {
                            Ok(newer) => request = newer,
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => return,
                        }
                    }
                    let placement = search::plan(
                        &worker_resources,
                        &request.board,
                        request.piece,
                        request.counter,
                        &config,
                        Scoring::Versus {
                            incoming_rows: request.incoming_rows,
                        },
                    );
                    let response = Response {
                        id: request.id,
                        board: request.board,
                        piece: request.piece,
                        placement,
                    };
                    if response_tx.send(response).is_err() {
                        return;
                    }
                }
            })
            .expect("cannot start the good-bot search thread");
        let mut bot = GoodBot {
            game: Match::new(resources.clone()),
            resources,
            plan: None,
            stuck: None,
            requests,
            responses,
            pending: None,
            next_id: 0,
        };
        bot.refresh();
        bot
    }

    /// The bot's own copy of the match, with itself as player 0.
    pub fn simulation(&self) -> &Match {
        &self.game
    }

    /// Makes sure there is a plan for the current state, or a search on the
    /// way.
    fn refresh(&mut self) {
        let own = self.game.game(0);
        if planned_action(&self.plan, own).is_some() {
            return;
        }
        self.plan = None;
        let Some(piece) = own.current_piece() else {
            return;
        };
        let board = own.board().clone();
        let counter = own.frames_since_drop();

        if let Some(response) = self.take_response() {
            match response.placement {
                Some(placement) if response.board == board => {
                    if let Some(placement) =
                        self.reuse(&board, response.piece, piece, counter, placement)
                    {
                        let plan = Plan::new(board.clone(), placement);
                        if plan.action_for(&board, piece).is_some() {
                            self.plan = Some(plan);
                            return;
                        }
                    }
                }
                None if response.board == board && response.piece == piece => {
                    self.stuck = Some((board, piece));
                    return;
                }
                _ => {}
            }
        }

        let already_asked = self
            .pending
            .as_ref()
            .is_some_and(|(_, b, p)| *b == board && *p == piece);
        if !already_asked {
            let id = self.next_id;
            self.next_id += 1;
            let request = Request {
                id,
                board: board.clone(),
                piece,
                counter,
                incoming_rows: self.game.garbage(0).total_rows(),
            };
            // A send only fails if the worker died; then the bot just idles.
            if self.requests.send(request).is_ok() {
                self.pending = Some((id, board, piece));
            }
        }
    }

    /// Adapts a plan to a piece that fell while the search ran, by skipping
    /// leading `Down` moves or replaying from the lower position. Accepted
    /// only if it still locks on the same cells.
    fn reuse(
        &self,
        board: &Board,
        planned_from: ActivePiece,
        now: ActivePiece,
        counter: u32,
        placement: Placement,
    ) -> Option<Placement> {
        let fallen = planned_from.row - now.row;
        let same_column = ActivePiece { row: now.row, ..planned_from } == now;
        if fallen < 0 || !same_column {
            return None;
        }
        let leading_downs = placement
            .moves
            .iter()
            .take_while(|&&m| m == search::Move::Down)
            .count();
        let mut options = Vec::new();
        if fallen as usize <= leading_downs {
            options.push(placement.moves[fallen as usize..].to_vec());
        }
        if fallen > 0 {
            options.push(placement.moves.clone());
        }
        let target = search::sorted_cells(&self.resources, placement.piece);
        options.into_iter().find_map(|moves| {
            let (actions, expected) = search::compile(&self.resources, board, now, counter, &moves)?;
            let last = *expected.last()?;
            let lands = search::drop_position(&self.resources, board, last);
            (search::sorted_cells(&self.resources, lands) == target).then(|| Placement {
                actions,
                expected,
                moves,
                ..placement.clone()
            })
        })
    }

    fn take_response(&mut self) -> Option<Response> {
        let mut newest = None;
        while let Ok(response) = self.responses.try_recv() {
            if self.pending.as_ref().is_some_and(|(id, _, _)| *id == response.id) {
                newest = Some(response);
            }
        }
        if newest.is_some() {
            self.pending = None;
        }
        newest
    }
}

impl MultiPlayerBot for GoodBot {
    fn new(config: &Path) -> Self {
        GoodBot::with_resources(load(config), SearchConfig::default())
    }

    fn get_move(&self) -> TetrisAction {
        let own = self.game.game(0);
        let Some(piece) = own.current_piece() else {
            return TetrisAction::E;
        };
        if let Some(action) = planned_action(&self.plan, own) {
            return action.into();
        }
        if self.stuck.as_ref().is_some_and(|(b, p)| b == own.board() && *p == piece) {
            return TetrisAction::H;
        }
        TetrisAction::E
    }

    fn update_with(&mut self, p_actions: &[TetrisAction]) {
        let &[own, other] = p_actions else {
            panic!(
                "update_with needs 2 actions (own, opponent), got {}",
                p_actions.len()
            );
        };
        let own = Action::from(own);
        follow(&mut self.plan, self.game.game(0), own);
        self.game.step([own, Action::from(other)]);
        self.refresh();
    }
}

/// `bad-bot`: hard drops every frame.
pub struct BadBot;

impl MultiPlayerBot for BadBot {
    fn new(_config: &Path) -> Self {
        BadBot
    }

    fn get_move(&self) -> TetrisAction {
        TetrisAction::H
    }

    fn update_with(&mut self, _p_actions: &[TetrisAction]) {}
}

/// A cheap bot for load generation: `good-bot`'s versus scoring, but only
/// the current piece (depth 1) and on the calling thread. `pause` sets its
/// skill: it idles that many ticks before each piece, so it places fewer
/// pieces and sends less garbage.
pub struct LightBot {
    resources: Resources,
    game: Match,
    plan: Option<Plan>,
    pause: u32,
    waited: u32,
}

impl LightBot {
    /// `resources` must carry the game's seed.
    pub fn with_resources(resources: Resources, pause: u32) -> LightBot {
        LightBot { game: Match::new(resources.clone()), resources, plan: None, pause, waited: 0 }
    }

    fn replan(&mut self) {
        let own = self.game.game(0);
        if planned_action(&self.plan, own).is_some() {
            return;
        }
        let config = SearchConfig { depth: 1, threads: 1 };
        let scoring = Scoring::Versus { incoming_rows: self.game.garbage(0).total_rows() };
        self.plan = own.current_piece().and_then(|piece| {
            let board = own.board();
            search::plan(&self.resources, board, piece, own.frames_since_drop(), &config, scoring)
                .map(|placement| Plan::new(board.clone(), placement))
        });
    }
}

impl MultiPlayerBot for LightBot {
    fn new(config: &Path) -> Self {
        LightBot::with_resources(load(config), 0)
    }

    fn get_move(&self) -> TetrisAction {
        let own = self.game.game(0);
        if self.waited < self.pause || own.current_piece().is_none() {
            return TetrisAction::E;
        }
        planned_action(&self.plan, own).map_or(TetrisAction::H, TetrisAction::from)
    }

    fn update_with(&mut self, p_actions: &[TetrisAction]) {
        let own = Action::from(p_actions[0]);
        follow(&mut self.plan, self.game.game(0), own);
        let locked = self.game.step([own, Action::from(p_actions[1])]).steps[0].locked;
        if locked {
            self.waited = 0;
        } else if self.waited < self.pause {
            self.waited += 1;
        }
        if self.waited >= self.pause {
            self.replan();
        }
    }
}
