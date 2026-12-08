//! `--mode async`: tokio tasks instead of threads, same structure. Locks are
//! `std::sync::Mutex`, only ever held between awaits.

use std::io;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use super::peer::{Game, Outbox, Peer, SharedLobby};
use super::{GameConfig, Lobby, PAIR_EVERY, Pairing};
use crate::connection::LineBuf;

type Out = UnboundedSender<String>;

/// Each connection's writer task drains this in order, so sending never
/// awaits and a reply bigger than the socket buffer still arrives whole.
impl Outbox for Out {
    fn send(&self, text: &str) -> bool {
        UnboundedSender::send(self, text.to_string()).is_ok()
    }
}

struct Shared {
    config: GameConfig,
    lobby: SharedLobby<Out>,
}

pub fn run(
    listener: std::net::TcpListener,
    config: GameConfig,
    lobby: Lobby<Arc<Peer<Out>>>,
) -> io::Result<()> {
    let shared = Arc::new(Shared {
        config,
        lobby: Mutex::new(lobby),
    });
    tokio::runtime::Runtime::new()?.block_on(async move {
        listener.set_nonblocking(true)?;
        let listener = tokio::net::TcpListener::from_std(listener)?;
        tokio::spawn(pair_forever(Arc::clone(&shared)));
        loop {
            if let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serve(Arc::clone(&shared), stream));
            }
        }
    })
}

async fn serve(shared: Arc<Shared>, stream: TcpStream) {
    let _ = stream.set_nodelay(true);
    let (mut reader, mut writer) = stream.into_split();
    let (out, mut outgoing) = unbounded_channel::<String>();
    tokio::spawn(async move {
        while let Some(text) = outgoing.recv().await {
            if writer.write_all(text.as_bytes()).await.is_err() {
                break; // dropping `outgoing` makes later sends fail
            }
        }
    });
    let peer = Peer::new(out);
    let mut lines = LineBuf::default();
    let mut buf = [0; 1024];
    while let Ok(n @ 1..) = reader.read(&mut buf).await {
        lines.push(&buf[..n], |line| peer.handle_line(&shared.lobby, line));
    }
    peer.disconnected(&shared.lobby);
}

async fn pair_forever(shared: Arc<Shared>) {
    let mut interval = tokio::time::interval(PAIR_EVERY);
    loop {
        interval.tick().await;
        let pairings = shared.lobby.lock().unwrap().pair(Instant::now());
        for pairing in pairings {
            tokio::spawn(play(Arc::clone(&shared), pairing));
        }
    }
}

async fn play(shared: Arc<Shared>, pairing: Pairing<Arc<Peer<Out>>>) {
    let mut game = Game::start(pairing, &shared.config);
    loop {
        tokio::time::sleep_until(game.deadline().into()).await;
        if !game.tick() {
            break;
        }
    }
    let files = game.finish(&shared.lobby);
    // File I/O blocks, so it runs off the async workers.
    let _ = tokio::task::spawn_blocking(move || files.write(&shared.config)).await;
}
