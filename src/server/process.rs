//! `--mode multi-process`, with no threads anywhere. The parent is one
//! event loop (mio) for registration, leaderboard and matchmaking. Each game
//! runs in a child process: player 0's socket is its stdin, player 1's its
//! stdout, and its exit code is the result. While a child plays, the parent
//! stops watching those sockets; once it reaps the child it records the
//! result and takes the connections back.

use std::collections::HashMap;
use std::env;
use std::io::{self, ErrorKind, Read, Write};
use std::net::TcpListener;
use std::os::fd::{AsFd, FromRawFd};
use std::process::{self, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use mio::net::TcpStream;
use mio::{Events, Interest, Poll, Token};

use super::{Args, GameConfig, GameFiles, Lobby, PAIR_EVERY};
use crate::connection::{ConnState, LineBuf, route};
use crate::protocol::ServerMessage;
use crate::session::{GameEnd, GameSession};
use crate::tick_stats::{TICK_PERIOD, TickStats};

const LISTENER: Token = Token(0);
/// Bounds how long a finished child waits to be reaped.
const POLL_TIMEOUT: Duration = Duration::from_millis(5);
/// Unsent output beyond this means the peer isn't reading; it is dropped.
const MAX_UNSENT: usize = 4 << 20;

struct Conn {
    stream: TcpStream,
    lines: LineBuf,
    state: ConnState,
    queued_as: Option<String>,
    /// Bytes the socket hasn't accepted yet; sent when it becomes writable.
    unsent: Vec<u8>,
    watching_writes: bool,
}

struct Running {
    names: [String; 2],
    tokens: [Token; 2],
}

struct Server {
    poll: Poll,
    lobby: Lobby<Token>,
    conns: HashMap<Token, Conn>,
    games: HashMap<i32, Running>,
    child_args: Vec<String>,
}

pub fn run(listener: TcpListener, args: &Args, lobby: Lobby<Token>) -> io::Result<()> {
    listener.set_nonblocking(true)?;
    let mut listener = mio::net::TcpListener::from_std(listener);
    let poll = Poll::new()?;
    poll.registry()
        .register(&mut listener, LISTENER, Interest::READABLE)?;
    let mut server = Server {
        poll,
        lobby,
        conns: HashMap::new(),
        games: HashMap::new(),
        child_args: child_args(args),
    };
    let mut events = Events::with_capacity(1024);
    let mut next_token = 1;
    let mut last_pairing = Instant::now();
    loop {
        if let Err(e) = server.poll.poll(&mut events, Some(POLL_TIMEOUT)) {
            if e.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        for event in &events {
            if event.token() != LISTENER {
                if event.is_writable() {
                    server.flush(event.token());
                }
                if event.is_readable() {
                    server.read(event.token());
                }
                continue;
            }
            while let Ok((mut stream, _)) = listener.accept() {
                let token = Token(next_token);
                next_token += 1;
                let _ = stream.set_nodelay(true);
                if server
                    .poll
                    .registry()
                    .register(&mut stream, token, Interest::READABLE)
                    .is_ok()
                {
                    let conn = Conn {
                        stream,
                        lines: LineBuf::default(),
                        state: ConnState::Idle,
                        queued_as: None,
                        unsent: Vec::new(),
                        watching_writes: false,
                    };
                    server.conns.insert(token, conn);
                }
            }
        }
        server.reap();
        if last_pairing.elapsed() >= PAIR_EVERY {
            last_pairing = Instant::now();
            server.pair();
        }
    }
}

impl Server {
    /// Reads until the socket would block (mio is edge-triggered).
    fn read(&mut self, token: Token) {
        let mut lines = Vec::new();
        let mut closed = false;
        let Some(conn) = self.conns.get_mut(&token) else {
            return;
        };
        let mut buf = [0; 1024];
        loop {
            match conn.stream.read(&mut buf) {
                Ok(0) => closed = true,
                Ok(n) => {
                    conn.lines
                        .push(&buf[..n], |line| lines.push(line.to_string()));
                    continue;
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => closed = true,
            }
            break;
        }
        for line in lines {
            self.handle_line(token, &line);
        }
        if closed {
            self.close(token);
        }
    }

    fn handle_line(&mut self, token: Token, line: &str) {
        let Some(conn) = self.conns.get_mut(&token) else {
            return;
        };
        let route = route(conn.state, line);
        let name = match &route {
            crate::connection::Route::Matchmake(name) => Some(name.clone()),
            _ => None,
        };
        let (reply, queued) = self.lobby.command(route, token, Instant::now());
        if queued {
            conn.state = ConnState::Queued;
            conn.queued_as = name;
        }
        self.send(token, &reply);
    }

    fn send(&mut self, token: Token, text: &str) {
        if let Some(conn) = self.conns.get_mut(&token) {
            conn.unsent.extend_from_slice(text.as_bytes());
            self.flush(token);
        }
    }

    /// Writes what the socket takes now and watches for writability only
    /// while something is left.
    fn flush(&mut self, token: Token) {
        let Some(conn) = self.conns.get_mut(&token) else {
            return;
        };
        while !conn.unsent.is_empty() {
            match conn.stream.write(&conn.unsent) {
                Ok(n) => drop(conn.unsent.drain(..n)),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => return self.close(token),
            }
        }
        if conn.unsent.len() > MAX_UNSENT {
            return self.close(token);
        }
        let want = !conn.unsent.is_empty();
        if want != conn.watching_writes {
            conn.watching_writes = want;
            let interest = match want {
                true => Interest::READABLE | Interest::WRITABLE,
                false => Interest::READABLE,
            };
            let _ = self
                .poll
                .registry()
                .reregister(&mut conn.stream, token, interest);
        }
    }

    fn close(&mut self, token: Token) {
        if let Some(mut conn) = self.conns.remove(&token) {
            if let Some(name) = conn.queued_as.take() {
                self.lobby.leave(&name);
            }
            let _ = self.poll.registry().deregister(&mut conn.stream);
        }
    }

    fn pair(&mut self) {
        for pairing in self.lobby.pair(Instant::now()) {
            let mut fds = Vec::new();
            for (player, token) in pairing.conns.iter().enumerate() {
                let start = ServerMessage::GameStart {
                    player,
                    seed: pairing.seed,
                }
                .encode();
                self.send(*token, &start);
                let Some(conn) = self.conns.get_mut(token) else {
                    continue;
                };
                if !conn.unsent.is_empty() {
                    // It hasn't read its earlier replies, so the game can't
                    // have the socket yet; treat it as gone.
                    self.close(*token);
                    continue;
                }
                conn.state = ConnState::Playing;
                conn.queued_as = None;
                let _ = self.poll.registry().deregister(&mut conn.stream);
                if let Ok(fd) = conn.stream.as_fd().try_clone_to_owned() {
                    fds.push(fd);
                }
            }
            let child = match <[_; 2]>::try_from(fds) {
                Ok([p0, p1]) => env::current_exe().and_then(|exe| {
                    Command::new(exe)
                        .args(&self.child_args)
                        .args([
                            "--child-game",
                            &pairing.id,
                            "--child-seed",
                            &pairing.seed.to_string(),
                        ])
                        .stdin(Stdio::from(p0))
                        .stdout(Stdio::from(p1))
                        .spawn()
                }),
                Err(_) => Err(io::Error::other("a player left before the game started")),
            };
            let running = Running {
                names: pairing.names,
                tokens: pairing.conns,
            };
            match child {
                // Dropping `Child` neither waits nor kills; `reap` waits.
                Ok(child) => {
                    self.games.insert(child.id() as i32, running);
                }
                Err(e) => {
                    eprintln!("cannot start game {}: {e}", pairing.id);
                    self.lobby.abandon(&running.names);
                    running.tokens.iter().for_each(|t| self.close(*t));
                }
            }
        }
    }

    fn reap(&mut self) {
        loop {
            let mut status = 0;
            let pid = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
            if pid <= 0 {
                return;
            }
            let Some(game) = self.games.remove(&pid) else {
                continue;
            };
            let code = libc::WIFEXITED(status).then(|| libc::WEXITSTATUS(status));
            match code.and_then(decode_result) {
                Some(end) => self.lobby.finish(&game.names, end),
                None => {
                    eprintln!("game child {pid} failed (status {status})");
                    self.lobby.abandon(&game.names);
                }
            }
            for token in game.tokens {
                let Some(conn) = self.conns.get_mut(&token) else {
                    continue;
                };
                conn.state = ConnState::Idle;
                // Re-registering reports anything that arrived meanwhile.
                if self
                    .poll
                    .registry()
                    .register(&mut conn.stream, token, Interest::READABLE)
                    .is_err()
                {
                    self.close(token);
                }
            }
        }
    }
}

/// The flags a game child needs.
fn child_args(args: &Args) -> Vec<String> {
    let mut out = vec![
        "--resources".to_string(),
        args.resources.display().to_string(),
        "--max-game-ticks".to_string(),
        args.max_game_ticks.to_string(),
    ];
    for (flag, dir) in [
        ("--trace-dir", &args.trace_dir),
        ("--tick-stats", &args.tick_stats),
    ] {
        if let Some(dir) = dir {
            out.push(flag.to_string());
            out.push(dir.display().to_string());
        }
    }
    out
}

fn encode_result(end: GameEnd) -> i32 {
    match end {
        GameEnd::Winner(player) => player as i32,
        GameEnd::Draw => 2,
    }
}

fn decode_result(code: i32) -> Option<GameEnd> {
    match code {
        0 | 1 => Some(GameEnd::Winner(code as usize)),
        2 => Some(GameEnd::Draw),
        _ => None,
    }
}

/// The game child: plays on fds 0 and 1, writes the files, exits with the
/// result. Inputs are read when each tick fires, which is the same as
/// filling the slot on arrival: the first input since the last tick wins.
/// Must not print to stdout, which is player 1.
pub fn run_child(config: &GameConfig, id: &str, seed: u64) -> ! {
    // SAFETY: the parent set fds 0 and 1 to the players' sockets, which
    // nothing else in this process owns.
    let sockets = [0, 1].map(|fd| unsafe { std::net::TcpStream::from_raw_fd(fd) });
    let mut session = GameSession::new(&config.resources, seed, config.max_ticks);
    let mut lines = [LineBuf::default(), LineBuf::default()];
    let mut stats = TickStats::new(TICK_PERIOD, config.max_ticks as usize);
    let start = Instant::now();
    let mut buf = [0; 1024];
    while !session.is_over() {
        let deadline = stats.next_due(start + TICK_PERIOD);
        thread::sleep(deadline.saturating_duration_since(Instant::now()));
        let woke = Instant::now();
        for (player, mut socket) in sockets.iter().enumerate() {
            loop {
                match socket.read(&mut buf) {
                    Ok(n @ 1..) => {
                        lines[player].push(&buf[..n], |l| session.handle_line(player, l))
                    }
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Ok(0) | Err(_) => {
                        session.disconnect(player);
                        break;
                    }
                }
            }
        }
        if session.is_over() {
            break;
        }
        stats.record(woke);
        let frame = session.tick().frame().encode();
        for (player, mut socket) in sockets.iter().enumerate() {
            // Non-blocking: a full buffer means the peer stopped reading.
            if socket.write_all(frame.as_bytes()).is_err() {
                session.disconnect(player);
            }
        }
    }
    let end = session.result().expect("the game is over");
    for (player, mut socket) in sockets.iter().enumerate() {
        let _ = socket.write_all(
            ServerMessage::GameOver(end.outcome_for(player))
                .encode()
                .as_bytes(),
        );
    }
    let files = GameFiles {
        id: id.to_string(),
        trace: session.trace(),
        tick_stats: stats.render(),
    };
    files.write(config);
    process::exit(encode_result(end));
}
