//! The connection and game logic shared by the threads and async servers.
//! Only how bytes are written ([`Outbox`]) and how time passes differ.
//!
//! Lock order: a peer's `state`, then the lobby or a game's session. Nothing
//! that holds the lobby or a session takes a peer's `state`.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::{GameConfig, GameFiles, Lobby, Pairing};
use crate::connection::{ConnState, Route, route};
use crate::protocol::ServerMessage;
use crate::session::GameSession;
use crate::tick_stats::{TICK_PERIOD, TickStats};

/// Where a peer's outgoing lines go. `false` means the peer is gone.
pub trait Outbox: Send + Sync + 'static {
    fn send(&self, text: &str) -> bool;
}

pub enum PeerState {
    Idle,
    Queued(String),
    Playing(Arc<Mutex<GameSession>>, usize),
}

pub struct Peer<O> {
    pub out: O,
    state: Mutex<PeerState>,
}

pub type SharedLobby<O> = Mutex<Lobby<Arc<Peer<O>>>>;

impl<O: Outbox> Peer<O> {
    pub fn new(out: O) -> Arc<Peer<O>> {
        Arc::new(Peer {
            out,
            state: Mutex::new(PeerState::Idle),
        })
    }

    pub fn handle_line(self: &Arc<Self>, lobby: &SharedLobby<O>, line: &str) {
        let mut state = self.state.lock().unwrap();
        let conn_state = match &*state {
            PeerState::Idle => ConnState::Idle,
            PeerState::Queued(_) => ConnState::Queued,
            PeerState::Playing(..) => ConnState::Playing,
        };
        match route(conn_state, line) {
            Route::Input(action) => {
                if let PeerState::Playing(session, player) = &*state {
                    session.lock().unwrap().submit(*player, action);
                }
            }
            Route::Ignore => {}
            command => {
                let name = match &command {
                    Route::Matchmake(name) => Some(name.clone()),
                    _ => None,
                };
                let (reply, queued) =
                    lobby
                        .lock()
                        .unwrap()
                        .command(command, Arc::clone(self), Instant::now());
                if let (true, Some(name)) = (queued, name) {
                    *state = PeerState::Queued(name);
                }
                // Sent while holding `state`, so QUEUING precedes GAME_START.
                self.out.send(&reply);
            }
        }
    }

    pub fn disconnected(&self, lobby: &SharedLobby<O>) {
        match std::mem::replace(&mut *self.state.lock().unwrap(), PeerState::Idle) {
            PeerState::Idle => {}
            PeerState::Queued(name) => lobby.lock().unwrap().leave(&name),
            PeerState::Playing(session, player) => {
                session.lock().unwrap().disconnect(player);
            }
        }
    }
}

/// One running game. The caller sleeps until [`Game::deadline`], calls
/// [`Game::tick`] until it returns false, then [`Game::finish`].
pub struct Game<O> {
    pairing: Pairing<Arc<Peer<O>>>,
    session: Arc<Mutex<GameSession>>,
    stats: TickStats,
    start: Instant,
}

impl<O: Outbox> Game<O> {
    pub fn start(pairing: Pairing<Arc<Peer<O>>>, config: &GameConfig) -> Game<O> {
        let session = GameSession::new(&config.resources, pairing.seed, config.max_ticks);
        let session = Arc::new(Mutex::new(session));
        for (player, peer) in pairing.conns.iter().enumerate() {
            *peer.state.lock().unwrap() = PeerState::Playing(Arc::clone(&session), player);
            peer.out.send(
                &ServerMessage::GameStart {
                    player,
                    seed: pairing.seed,
                }
                .encode(),
            );
        }
        Game {
            pairing,
            session,
            stats: TickStats::new(TICK_PERIOD, config.max_ticks as usize),
            start: Instant::now(),
        }
    }

    /// When the next tick is due. Tick 0 comes one period after
    /// `GAME_START`, giving the players time for a first input.
    pub fn deadline(&self) -> Instant {
        self.stats.next_due(self.start + TICK_PERIOD)
    }

    /// Plays one tick and sends the frame. False once the game is over.
    pub fn tick(&mut self) -> bool {
        let woke = Instant::now();
        let tick = {
            let mut session = self.session.lock().unwrap();
            if session.is_over() {
                return false; // a player disconnected
            }
            session.tick()
        };
        self.stats.record(woke);
        let frame = tick.frame().encode();
        for (player, peer) in self.pairing.conns.iter().enumerate() {
            if !peer.out.send(&frame) {
                self.session.lock().unwrap().disconnect(player);
            }
        }
        tick.end.is_none()
    }

    /// Records the result, then frees both peers and sends `GAMEOVER`, so a
    /// peer's next `MATCHMAKE` finds it idle with an updated rating.
    pub fn finish(self, lobby: &SharedLobby<O>) -> GameFiles {
        let (end, trace) = {
            let session = self.session.lock().unwrap();
            (session.result().expect("the game is over"), session.trace())
        };
        lobby.lock().unwrap().finish(&self.pairing.names, end);
        for (player, peer) in self.pairing.conns.iter().enumerate() {
            *peer.state.lock().unwrap() = PeerState::Idle;
            peer.out
                .send(&ServerMessage::GameOver(end.outcome_for(player)).encode());
        }
        GameFiles {
            id: self.pairing.id,
            trace,
            tick_stats: self.stats.render(),
        }
    }
}
