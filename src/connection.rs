//! Decides what a connection's line means, given where the connection is.
//! Every server mode routes lines through [`route`], so all three answer
//! malformed input the same way. [`LineBuf`] splits a byte stream into lines.

use crate::input::Action;
use crate::protocol::{Command, MAX_LINE_LEN};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnState {
    /// Connected, not queued. Also the state after `GAMEOVER`.
    Idle,
    /// Sent `MATCHMAKE` and got `QUEUING`.
    Queued,
    /// Between `GAME_START` and `GAMEOVER`.
    Playing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Register(String),
    Leaderboard,
    Matchmake(String),
    /// Put the action in this player's input slot.
    Input(Action),
    /// Reply `ERR` and keep the connection open.
    ReplyErr,
    /// Send nothing.
    Ignore,
}

/// - `Playing`: a valid `INPUT` is routed; every other line is ignored, so
///   the input slot keeps what it had.
/// - `Idle` / `Queued`: control commands are routed; malformed lines and
///   `INPUT` get `ERR`, as does `MATCHMAKE` while already queued.
pub fn route(state: ConnState, line: &str) -> Route {
    match (state, Command::parse(line)) {
        (ConnState::Playing, Some(Command::Input(action))) => Route::Input(action),
        (ConnState::Playing, _) => Route::Ignore,
        (_, Some(Command::Register(name))) => Route::Register(name),
        (_, Some(Command::Leaderboard)) => Route::Leaderboard,
        (ConnState::Idle, Some(Command::Matchmake(name))) => Route::Matchmake(name),
        _ => Route::ReplyErr,
    }
}

/// Splits received bytes into lines. A line longer than [`MAX_LINE_LEN`] is
/// reported once, as an empty (malformed) line, and the rest of it is dropped.
#[derive(Default)]
pub struct LineBuf {
    buf: Vec<u8>,
    skipping: bool,
}

impl LineBuf {
    /// Appends `bytes` and calls `on_line` for each complete line (without
    /// the `\n`). Invalid UTF-8 becomes U+FFFD, which no command accepts.
    pub fn push(&mut self, bytes: &[u8], mut on_line: impl FnMut(&str)) {
        for &b in bytes {
            if b == b'\n' {
                if !self.skipping {
                    on_line(&String::from_utf8_lossy(&self.buf));
                }
                self.buf.clear();
                self.skipping = false;
            } else if !self.skipping {
                self.buf.push(b);
                if self.buf.len() > MAX_LINE_LEN {
                    self.buf.clear();
                    self.skipping = true;
                    on_line("");
                }
            }
        }
    }
}
