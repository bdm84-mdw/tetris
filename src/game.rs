//! Per-frame state machine.
//!
//! `frames_since_drop` resets only on a gravity drop or a new spawn; moving,
//! rotating and soft dropping don't reset it. A soft drop only lowers the
//! gravity threshold for that frame, and a piece in mid-air never locks.
//!
//! With `defer_spawns` (multiplayer), a lock waits for `spawn_next` so the
//! match can add garbage before the next piece spawns.

use crate::board::Board;
use crate::input::Action;
use crate::piece::{PieceKind, Rotation};
use crate::randomizer::PieceSource;
use crate::resources::{Offset, Resources};

/// `(col, row)` is the origin the tetrominoes.json offsets are relative to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActivePiece {
    pub kind: PieceKind,
    pub col: i32,
    pub row: i32,
    pub rotation: Rotation,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StepResult {
    pub locked: bool,
    pub lines_cleared: usize,
    pub topped_out: bool,
}

pub struct Game {
    resources: Resources,
    pieces: Box<dyn PieceSource + Send>,
    board: Board,
    current: ActivePiece,
    frames_since_drop: u32,
    topped_out: bool,
    defer_spawns: bool,
    awaiting_spawn: bool,
}

impl Game {
    pub fn new(resources: Resources, pieces: Box<dyn PieceSource + Send>) -> Game {
        let board = Board::new(resources.config.width, resources.config.height);
        Game::with_board(resources, pieces, board)
    }

    pub fn with_board(resources: Resources, pieces: Box<dyn PieceSource + Send>, board: Board) -> Game {
        let first = pieces.current();
        let mut game = Game {
            resources,
            pieces,
            board,
            current: ActivePiece {
                kind: first,
                col: 0,
                row: 0,
                rotation: Rotation::Spawn,
            },
            frames_since_drop: 0,
            topped_out: false,
            defer_spawns: false,
            awaiting_spawn: false,
        };
        game.current = game.spawn_position(first);
        game
    }

    pub fn step(&mut self, action: Action) -> StepResult {
        let mut result = StepResult::default();
        if self.topped_out {
            return result;
        }
        // Covers a caller that deferred the spawn and forgot `spawn_next`.
        self.spawn_next();

        let mut soft_dropping = false;
        match action {
            Action::Left => {
                self.try_move(-1, 0);
            }
            Action::Right => {
                self.try_move(1, 0);
            }
            Action::RotateClockwise => self.try_rotate(self.current.rotation.clockwise()),
            Action::RotateCounterClockwise => {
                self.try_rotate(self.current.rotation.counter_clockwise())
            }
            Action::SoftDrop => soft_dropping = true,
            Action::HardDrop => {
                // Skips the rest of the frame, so the next piece starts at
                // counter 0 (open question in the README; see
                // docs/spec-checklist.md).
                while self.try_move(0, -1) {}
                self.lock(&mut result);
                return result;
            }
            Action::Nothing => {}
        }

        self.frames_since_drop += 1;

        let config = &self.resources.config;
        let gravity = if soft_dropping {
            config.gravity.saturating_sub(config.gravity_decrease)
        } else {
            config.gravity
        };
        let can_fall = self.fits(self.moved(0, -1));
        if can_fall {
            if self.frames_since_drop >= gravity {
                self.current = self.moved(0, -1);
                self.frames_since_drop = 0;
            }
        } else if self.frames_since_drop >= config.lock_delay {
            self.lock(&mut result);
        }
        result
    }

    pub fn run(&mut self, actions: &[Action]) {
        for &action in actions {
            if self.topped_out {
                break;
            }
            self.step(action);
        }
    }

    pub fn board(&self) -> &Board {
        &self.board
    }

    pub fn current_piece(&self) -> Option<ActivePiece> {
        if self.topped_out || self.awaiting_spawn {
            None
        } else {
            Some(self.current)
        }
    }

    pub fn current_cells(&self) -> Option<[Offset; 4]> {
        self.current_piece().map(|piece| self.cells_of(piece))
    }

    /// Resets the frame counter. Panics if the piece doesn't fit.
    pub fn set_current_piece(&mut self, piece: ActivePiece) {
        assert!(self.fits(piece), "{piece:?} does not fit on the board");
        self.current = piece;
        self.frames_since_drop = 0;
    }

    pub fn frames_since_drop(&self) -> u32 {
        self.frames_since_drop
    }

    /// Lets the bot's search replay a plan from mid-fall.
    pub fn set_frames_since_drop(&mut self, frames: u32) {
        self.frames_since_drop = frames;
    }

    pub fn is_topped_out(&self) -> bool {
        self.topped_out
    }

    pub fn defer_spawns(&mut self) {
        self.defer_spawns = true;
    }

    pub fn spawn_next(&mut self) {
        if !self.awaiting_spawn {
            return;
        }
        self.awaiting_spawn = false;
        if self.topped_out {
            return;
        }
        self.pieces.advance();
        self.current = self.spawn_position(self.pieces.current());
        self.frames_since_drop = 0;
    }

    /// Tops the player out if garbage pushes a cell into the spawn rows.
    pub fn add_garbage(&mut self, rows: usize, hole: usize) -> bool {
        self.board.add_garbage(rows, hole);
        let height = self.board.height();
        if self.board.highest_filled_row().is_some_and(|row| row >= height) {
            self.topped_out = true;
        }
        self.topped_out
    }

    pub fn render(&self) -> String {
        let piece_cells: Vec<Offset> = match self.current_cells() {
            Some(cells) => cells.to_vec(),
            None => Vec::new(),
        };
        let mut out = String::new();
        for row in (0..(self.board.height() + 2) as i32).rev() {
            for col in 0..self.board.width() as i32 {
                let occupied = self.board.is_filled(col, row) || piece_cells.contains(&(col, row));
                out.push(if occupied { 'o' } else { '.' });
            }
            out.push('\n');
        }
        out
    }

    fn spawn_position(&self, kind: PieceKind) -> ActivePiece {
        ActivePiece {
            kind,
            col: (self.board.width() as i32 - 1) / 2,
            row: self.board.height() as i32,
            rotation: Rotation::Spawn,
        }
    }

    fn cells_of(&self, piece: ActivePiece) -> [Offset; 4] {
        self.resources
            .cells(piece.kind, piece.rotation)
            .map(|(dcol, drow)| (piece.col + dcol, piece.row + drow))
    }

    fn fits(&self, piece: ActivePiece) -> bool {
        self.board.fits(&self.cells_of(piece))
    }

    fn moved(&self, dcol: i32, drow: i32) -> ActivePiece {
        ActivePiece {
            col: self.current.col + dcol,
            row: self.current.row + drow,
            ..self.current
        }
    }

    fn try_move(&mut self, dcol: i32, drow: i32) -> bool {
        let candidate = self.moved(dcol, drow);
        if self.fits(candidate) {
            self.current = candidate;
            true
        } else {
            false
        }
    }

    fn try_rotate(&mut self, to: Rotation) {
        let from = self.current.rotation;
        for (dcol, drow) in self.resources.kick_offsets(self.current.kind, from, to) {
            let candidate = ActivePiece {
                rotation: to,
                ..self.moved(dcol, drow)
            };
            if self.fits(candidate) {
                self.current = candidate;
                return;
            }
        }
    }

    fn lock(&mut self, result: &mut StepResult) {
        let cells = self.cells_of(self.current);
        for &(col, row) in &cells {
            self.board.fill(col, row);
        }
        result.locked = true;

        // Top-out is checked before line clears ("partial lock out").
        let height = self.board.height() as i32;
        if cells.iter().any(|&(_, row)| row >= height) {
            self.topped_out = true;
            result.topped_out = true;
            return;
        }

        result.lines_cleared = self.board.clear_full_rows();

        self.awaiting_spawn = true;
        if !self.defer_spawns {
            self.spawn_next();
        }
    }
}
