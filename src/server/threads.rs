//! `--mode threads`: one thread per connection reads its lines, one thread
//! per game ticks it, and one thread pairs queued bots.

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::peer::{Game, Outbox, Peer, SharedLobby};
use super::{GameConfig, Lobby, PAIR_EVERY};
use crate::connection::LineBuf;

/// Our threads need little stack; the default 2 MiB per thread is reserved
/// address space that adds up with thousands of connections.
const STACK: usize = 256 * 1024;

impl Outbox for Mutex<TcpStream> {
    fn send(&self, text: &str) -> bool {
        self.lock().unwrap().write_all(text.as_bytes()).is_ok()
    }
}

struct Shared {
    config: GameConfig,
    lobby: SharedLobby<Mutex<TcpStream>>,
}

pub fn run(
    listener: TcpListener,
    config: GameConfig,
    lobby: Lobby<Arc<Peer<Mutex<TcpStream>>>>,
) -> io::Result<()> {
    let shared = Arc::new(Shared {
        config,
        lobby: Mutex::new(lobby),
    });
    let matchmaking = Arc::clone(&shared);
    spawn(move || pair_forever(matchmaking))?;
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let shared = Arc::clone(&shared);
        if let Err(e) = spawn(move || serve(&shared, stream)) {
            eprintln!("cannot start a connection thread: {e}");
        }
    }
    Ok(())
}

fn spawn(f: impl FnOnce() + Send + 'static) -> io::Result<()> {
    thread::Builder::new().stack_size(STACK).spawn(f).map(drop)
}

fn serve(shared: &Shared, stream: TcpStream) {
    let _ = stream.set_nodelay(true);
    // A peer that stops reading can't stall a game forever.
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let Ok(out) = stream.try_clone() else { return };
    let peer = Peer::new(Mutex::new(out));
    let mut lines = LineBuf::default();
    let mut buf = [0; 1024];
    let mut stream = stream;
    while let Ok(n @ 1..) = stream.read(&mut buf) {
        lines.push(&buf[..n], |line| peer.handle_line(&shared.lobby, line));
    }
    peer.disconnected(&shared.lobby);
}

fn pair_forever(shared: Arc<Shared>) {
    loop {
        thread::sleep(PAIR_EVERY);
        // Bound first: the lobby must be unlocked before games start.
        let pairings = shared.lobby.lock().unwrap().pair(Instant::now());
        for pairing in pairings {
            let mut game = Game::start(pairing, &shared.config);
            let shared = Arc::clone(&shared);
            let started = spawn(move || {
                loop {
                    let wait = game.deadline().saturating_duration_since(Instant::now());
                    thread::sleep(wait);
                    if !game.tick() {
                        break;
                    }
                }
                game.finish(&shared.lobby).write(&shared.config);
            });
            if let Err(e) = started {
                eprintln!("cannot start a game thread: {e}");
            }
        }
    }
}
