//! Black-box helpers: start the real `tetris-server` binary, talk to it with a
//! bare line-level TCP client (not `tetris-client`), and check its trace
//! files by replaying them in the Project 5 simulator.
#![allow(dead_code)] // each test binary uses a different subset

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use tempfile::TempDir;

use tetris_p6::input::Action;
use tetris_p6::multiplayer::Match;
use tetris_p6::protocol::seed_bytes;
use tetris_p6::testing::{load_resources, resources_dir};

pub const SERVER_BIN: &str = env!("CARGO_BIN_EXE_tetris-server");
pub const CLIENT_BIN: &str = env!("CARGO_BIN_EXE_tetris-client");

/// How long any single expected line may take before a test fails.
pub const TIMEOUT: Duration = Duration::from_secs(10);

// ---- Server modes -------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Threads,
    MultiProcess,
    Async,
}

impl Mode {
    pub fn flag(self) -> &'static str {
        match self {
            Mode::Threads => "threads",
            Mode::MultiProcess => "multi-process",
            Mode::Async => "async",
        }
    }
}

/// Generates one `#[test]` per server mode for each `fn name(mode: Mode)`.
/// Attributes such as `#[ignore]` may precede a name.
#[macro_export]
macro_rules! for_each_mode {
    ($( $(#[$attr:meta])* $test:ident ),* $(,)?) => {
        mod threads {
            $( $(#[$attr])* #[test] fn $test() { super::$test($crate::support::Mode::Threads) } )*
        }
        mod multi_process {
            $( $(#[$attr])* #[test] fn $test() { super::$test($crate::support::Mode::MultiProcess) } )*
        }
        mod async_mode {
            $( $(#[$attr])* #[test] fn $test() { super::$test($crate::support::Mode::Async) } )*
        }
    };
}

// ---- Running the server ----------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct ServerOptions {
    pub max_game_ticks: u64,
}

impl Default for ServerOptions {
    fn default() -> ServerOptions {
        ServerOptions { max_game_ticks: 600 }
    }
}

/// A server in its own temporary directory. Killed when dropped.
pub struct TestServer {
    pub mode: Mode,
    pub addr: SocketAddr,
    pub options: ServerOptions,
    child: Child,
    log: Arc<Mutex<Vec<String>>>,
    dir: TempDir,
}

impl TestServer {
    pub fn start(mode: Mode) -> TestServer {
        TestServer::with_options(mode, ServerOptions::default())
    }

    pub fn with_max_ticks(mode: Mode, max_game_ticks: u64) -> TestServer {
        TestServer::with_options(mode, ServerOptions { max_game_ticks })
    }

    pub fn with_options(mode: Mode, options: ServerOptions) -> TestServer {
        let dir = tempfile::tempdir().expect("temp dir");
        fs::create_dir_all(dir.path().join("traces")).unwrap();
        fs::create_dir_all(dir.path().join("ticks")).unwrap();
        let (child, addr, log) = spawn_server(mode, dir.path(), options);
        TestServer {
            mode,
            addr,
            options,
            child,
            log,
            dir,
        }
    }

    /// Kills the server (no chance to clean up) and starts it again on the
    /// same leaderboard, trace and tick-stats files.
    pub fn restart(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let (child, addr, log) = spawn_server(self.mode, self.dir.path(), self.options);
        self.child = child;
        self.addr = addr;
        self.log = log;
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Everything the server wrote to stderr so far.
    pub fn log(&self) -> String {
        self.log.lock().unwrap().join("\n")
    }

    pub fn connect(&self) -> Conn {
        Conn::connect(self.addr)
    }

    pub fn addr_string(&self) -> String {
        self.addr.to_string()
    }

    pub fn trace_dir(&self) -> PathBuf {
        self.dir.path().join("traces")
    }

    pub fn tick_stats_dir(&self) -> PathBuf {
        self.dir.path().join("ticks")
    }

    pub fn leaderboard_file(&self) -> PathBuf {
        self.dir.path().join("leaderboard.txt")
    }

    /// Waits until at least `n` trace files exist, then returns all of them.
    pub fn wait_for_traces(&self, n: usize) -> Vec<Trace> {
        let complete = |text: &str| text.ends_with('\n') && text.lines().count() == 3;
        let files = wait_for_files(&self.trace_dir(), n, complete);
        files.into_iter().map(|(path, text)| Trace::parse(&path, &text)).collect()
    }

    /// Waits until at least `n` tick-stats files exist; returns name -> text.
    pub fn wait_for_tick_stats(&self, n: usize) -> BTreeMap<String, String> {
        wait_for_files(&self.tick_stats_dir(), n, |text| text.ends_with('\n'))
            .into_iter()
            .map(|(path, text)| (file_name(&path), text))
            .collect()
    }

    /// The `LEADERBOARD` rows, from a fresh connection.
    pub fn leaderboard(&self) -> Vec<String> {
        self.connect().leaderboard()
    }

    /// Polls `LEADERBOARD` until it equals `expected` (the update may land
    /// just after `GAMEOVER` is sent).
    pub fn wait_for_leaderboard(&self, expected: &[&str]) {
        let deadline = Instant::now() + TIMEOUT;
        let mut conn = self.connect();
        loop {
            let rows = conn.leaderboard();
            if rows == expected {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "leaderboard never became {expected:#?}; last saw {rows:#?}"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if thread::panicking() {
            eprintln!("---- {} server stderr ----\n{}", self.mode.flag(), self.log());
        }
    }
}

fn spawn_server(
    mode: Mode,
    dir: &Path,
    options: ServerOptions,
) -> (Child, SocketAddr, Arc<Mutex<Vec<String>>>) {
    let mut child = Command::new(SERVER_BIN)
        .arg("--resources")
        .arg(resources_dir())
        .args(["--port", "0", "--mode", mode.flag()])
        .arg("--trace-dir")
        .arg(dir.join("traces"))
        .arg("--tick-stats")
        .arg(dir.join("ticks"))
        .arg("--max-game-ticks")
        .arg(options.max_game_ticks.to_string())
        .arg("--leaderboard")
        .arg(dir.join("leaderboard.txt"))
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("cannot start tetris-server");

    // Keep draining stderr for the server's whole life so it never blocks.
    let log = Arc::new(Mutex::new(Vec::new()));
    let (addr_tx, addr_rx) = mpsc::channel();
    let stderr = child.stderr.take().unwrap();
    let thread_log = Arc::clone(&log);
    thread::spawn(move || {
        for line in BufReader::new(stderr).lines() {
            let Ok(line) = line else { break };
            if let Some(rest) = line.split("listening on ").nth(1) {
                let _ = addr_tx.send(rest.trim().to_string());
            }
            thread_log.lock().unwrap().push(line);
        }
    });

    let printed = match addr_rx.recv_timeout(TIMEOUT) {
        Ok(addr) => addr,
        Err(_) => {
            let _ = child.kill();
            let status = child.wait().ok();
            thread::sleep(Duration::from_millis(50));
            panic!(
                "tetris-server --mode {} never printed `listening on <addr>` \
                 (exit status {status:?}); stderr:\n{}",
                mode.flag(),
                log.lock().unwrap().join("\n")
            );
        }
    };
    let mut addr: SocketAddr = printed
        .parse()
        .unwrap_or_else(|_| panic!("bad listening address {printed:?}"));
    if addr.ip().is_unspecified() {
        addr.set_ip([127, 0, 0, 1].into());
    }
    (child, addr, log)
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap().to_string_lossy().into_owned()
}

/// Polls until `n` complete files exist. Dotfiles are skipped, so a server
/// may write `.name.tmp` and rename it into place.
fn wait_for_files(dir: &Path, n: usize, complete: fn(&str) -> bool) -> Vec<(PathBuf, String)> {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let mut files: Vec<(PathBuf, String)> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.is_file() && !file_name(p).starts_with('.'))
            .map(|p| {
                let text = fs::read_to_string(&p).unwrap_or_default();
                (p, text)
            })
            .collect();
        files.sort();
        if files.len() >= n && files.iter().all(|(_, t)| complete(t)) {
            return files;
        }
        assert!(
            Instant::now() < deadline,
            "expected {n} files in {}, found {}",
            dir.display(),
            files.len()
        );
        thread::sleep(Duration::from_millis(20));
    }
}

// ---- A line-level connection --------------------------------------------------------

pub struct Conn {
    stream: TcpStream,
    reader: BufReader<TcpStream>,
    pending: Vec<u8>,
}

impl Conn {
    pub fn connect(addr: SocketAddr) -> Conn {
        let stream = TcpStream::connect_timeout(&addr, TIMEOUT).expect("connect to server");
        stream.set_nodelay(true).unwrap();
        let reader = BufReader::new(stream.try_clone().unwrap());
        Conn {
            stream,
            reader,
            pending: Vec::new(),
        }
    }

    /// Sends `line` plus `\n`.
    pub fn send(&mut self, line: &str) {
        self.send_raw(format!("{line}\n").as_bytes());
    }

    pub fn send_raw(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).expect("send to server");
    }

    /// Closes the connection, as a client crashing would.
    pub fn close(self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }

    /// The next line within `timeout`, without its `\n`. `None` on timeout.
    /// Panics if the server closed the connection or sent a bad line ending.
    pub fn try_recv(&mut self, timeout: Duration) -> Option<String> {
        match self.read_line(timeout) {
            Read::Line(line) => Some(line),
            Read::Timeout => None,
            Read::Closed => panic!("server closed the connection"),
        }
    }

    pub fn recv(&mut self) -> String {
        self.try_recv(TIMEOUT)
            .unwrap_or_else(|| panic!("no line from the server within {TIMEOUT:?}"))
    }

    pub fn expect(&mut self, expected: &str) {
        assert_eq!(self.recv(), expected);
    }

    /// Asserts the server sends nothing for `wait`.
    pub fn expect_silence(&mut self, wait: Duration) {
        if let Some(line) = self.try_recv(wait) {
            panic!("expected no reply, got {line:?}");
        }
    }

    /// True if the server closes the connection within `timeout`.
    pub fn closed_within(&mut self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            match self.read_line(left) {
                Read::Closed => return true,
                Read::Timeout => return false,
                Read::Line(_) => {}
            }
        }
    }

    fn read_line(&mut self, timeout: Duration) -> Read {
        self.stream
            .set_read_timeout(Some(timeout.max(Duration::from_millis(1))))
            .unwrap();
        match self.reader.read_until(b'\n', &mut self.pending) {
            Ok(_) if self.pending.ends_with(b"\n") => {
                let mut bytes = std::mem::take(&mut self.pending);
                bytes.pop();
                let line = String::from_utf8(bytes).expect("server sent non-UTF-8");
                assert!(line.is_ascii(), "server sent non-ASCII line {line:?}");
                assert!(!line.contains('\r'), "server lines end in \\n only: {line:?}");
                Read::Line(line)
            }
            Ok(_) => Read::Closed,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                Read::Timeout
            }
            Err(_) => Read::Closed,
        }
    }

    // ---- Protocol steps that must succeed ----

    pub fn register(&mut self, name: &str) {
        self.send(&format!("REGISTER {name}"));
        self.expect("OK");
    }

    pub fn matchmake(&mut self, name: &str) {
        self.send(&format!("MATCHMAKE {name}"));
        self.expect("QUEUING");
    }

    /// Reads `GAME_START <id> <seed>`.
    pub fn await_game_start(&mut self) -> (usize, u64) {
        let line = self.recv();
        parse_game_start(&line).unwrap_or_else(|| panic!("expected GAME_START, got {line:?}"))
    }

    /// After a game in which this client sent `INPUT`s: the last one may reach
    /// the server after `GAMEOVER` and get `ERR`. Skips at most one such `ERR`.
    pub fn drain_stray_err(&mut self) {
        if let Some(line) = self.try_recv(Duration::from_millis(100)) {
            assert_eq!(line, "ERR", "unexpected line after GAMEOVER");
        }
    }

    /// Sends `LEADERBOARD` and returns the rows (checking the header count).
    pub fn leaderboard(&mut self) -> Vec<String> {
        self.send("LEADERBOARD");
        self.leaderboard_reply()
    }

    /// Reads one `LEADERBOARD` reply and returns its rows.
    pub fn leaderboard_reply(&mut self) -> Vec<String> {
        let header = self.recv();
        let n: usize = header
            .strip_prefix("LEADERBOARD ")
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("expected `LEADERBOARD <n>`, got {header:?}"));
        (0..n).map(|_| self.recv()).collect()
    }
}

enum Read {
    Line(String),
    Timeout,
    Closed,
}

pub fn parse_game_start(line: &str) -> Option<(usize, u64)> {
    let mut parts = line.split(' ');
    if parts.next()? != "GAME_START" {
        return None;
    }
    let id: usize = parts.next()?.parse().ok()?;
    let seed: u64 = parts.next()?.parse().ok()?;
    (id <= 1 && parts.next().is_none()).then_some((id, seed))
}

// ---- Frames and games -----------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub tick: u64,
    pub actions: [char; 2],
}

pub fn parse_frame(line: &str) -> Option<Frame> {
    let parts: Vec<&str> = line.split(' ').collect();
    let [verb, tick, a, b] = parts.as_slice() else {
        return None;
    };
    if *verb != "FRAME" {
        return None;
    }
    let action = |s: &str| {
        let mut chars = s.chars();
        let c = chars.next()?;
        (chars.next().is_none() && "CWLRDHE".contains(c)).then_some(c)
    };
    Some(Frame {
        tick: tick.parse().ok()?,
        actions: [action(a)?, action(b)?],
    })
}

/// Asserts the frames are ticks 0, 1, 2, ... with no gaps.
pub fn assert_consecutive(frames: &[Frame]) {
    for (k, frame) in frames.iter().enumerate() {
        assert_eq!(frame.tick, k as u64, "frames must count up from 0 without gaps");
    }
}

/// One side of a started game.
pub struct Player {
    pub conn: Conn,
    pub name: String,
    pub id: usize,
    pub seed: u64,
}

/// Registers both names, queues them, and returns them as `[player 0,
/// player 1]` once both have `GAME_START`.
pub fn start_game(server: &TestServer, a: &str, b: &str) -> [Player; 2] {
    let mut players = [a, b].map(|name| {
        let mut conn = server.connect();
        conn.register(name);
        (conn, name.to_string())
    });
    for (conn, name) in &mut players {
        conn.matchmake(name);
    }
    let [mut first, mut second] = players.map(|(mut conn, name)| {
        let (id, seed) = conn.await_game_start();
        Player { conn, name, id, seed }
    });
    assert_ne!(first.id, second.id, "players must be 0 and 1");
    assert_eq!(first.seed, second.seed, "both players get the same seed");
    if first.id == 1 {
        std::mem::swap(&mut first, &mut second);
    }
    [first, second]
}

/// What each player saw during a game.
#[derive(Debug, Default)]
pub struct GameLog {
    pub frames: [Vec<Frame>; 2],
    /// `WIN`, `LOSS` or `DRAW`.
    pub outcomes: [String; 2],
    /// Anything other than `FRAME` and `GAMEOVER` (there should be nothing).
    pub other: [Vec<String>; 2],
}

impl GameLog {
    /// Player `p`'s applied actions, as the frames report them.
    pub fn applied(&self, p: usize) -> String {
        self.frames[p].iter().map(|f| f.actions[p]).collect()
    }
}

/// Bytes to send for one `INPUT`.
pub fn input(c: char) -> Option<Vec<u8>> {
    Some(format!("INPUT {c}\n").into_bytes())
}

/// Plays a started game to the end. If the policy sends inputs, call
/// [`Conn::drain_stray_err`] before reusing a connection. `policy(player, k)` returns the bytes to
/// send after `GAME_START` (k = 0) and after `FRAME k-1` (k >= 1), if any.
/// Both connections are read in lockstep; the server sends each frame to
/// both, so neither falls behind.
#[allow(clippy::needless_range_loop)] // p indexes players, log and done together
pub fn play_game(
    players: &mut [Player; 2],
    mut policy: impl FnMut(usize, u64) -> Option<Vec<u8>>,
) -> GameLog {
    let mut log = GameLog::default();
    for p in 0..2 {
        if let Some(bytes) = policy(p, 0) {
            players[p].conn.send_raw(&bytes);
        }
    }
    let mut done = [false; 2];
    while !done.iter().all(|&d| d) {
        for p in 0..2 {
            if done[p] {
                continue;
            }
            let line = players[p].conn.recv();
            if let Some(frame) = parse_frame(&line) {
                log.frames[p].push(frame);
                if let Some(bytes) = policy(p, frame.tick + 1) {
                    players[p].conn.send_raw(&bytes);
                }
            } else if let Some(outcome) = line.strip_prefix("GAMEOVER ") {
                log.outcomes[p] = outcome.to_string();
                done[p] = true;
            } else {
                log.other[p].push(line);
            }
        }
    }
    for p in 0..2 {
        assert_consecutive(&log.frames[p]);
        assert!(log.other[p].is_empty(), "player {p} got stray lines {:?}", log.other[p]);
    }
    assert_eq!(log.frames[0], log.frames[1], "both players get the same frames");
    log
}

// ---- Traces -----------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Trace {
    pub path: PathBuf,
    pub seed: u64,
    pub actions: [String; 2],
}

impl Trace {
    /// Three lines: the seed, player 0's actions, player 1's actions.
    pub fn parse(path: &Path, text: &str) -> Trace {
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3, "{}: trace must have 3 lines:\n{text}", path.display());
        let seed = lines[0]
            .parse()
            .unwrap_or_else(|_| panic!("{}: first line must be a u64 seed", path.display()));
        for line in &lines[1..] {
            assert!(
                line.chars().all(|c| "CWLRDHE".contains(c)),
                "{}: bad action line {line:?}",
                path.display()
            );
        }
        assert_eq!(
            lines[1].len(),
            lines[2].len(),
            "{}: both players have one action per tick",
            path.display()
        );
        Trace {
            path: path.to_path_buf(),
            seed,
            actions: [lines[1].to_string(), lines[2].to_string()],
        }
    }

    pub fn len(&self) -> usize {
        self.actions[0].len()
    }

    /// Finds the trace for a game by its seed and applied actions.
    pub fn find<'a>(traces: &'a [Trace], seed: u64, p0: &str) -> &'a Trace {
        traces
            .iter()
            .find(|t| t.seed == seed && t.actions[0] == p0)
            .unwrap_or_else(|| panic!("no trace with seed {seed} matching the frames"))
    }
}

/// How a trace replays in the Project 5 simulator.
#[derive(Debug, PartialEq, Eq)]
pub enum Replay {
    /// The game is still running after the last action.
    Unfinished,
    /// The game ended on exactly the last action, with these players topped out.
    EndedOnLastTick { topped_out: [bool; 2] },
}

/// Replays a trace from its seed. Panics if the game ends before the last
/// action: the server must not record ticks after the game is over.
pub fn replay(trace: &Trace) -> Replay {
    let mut resources = load_resources();
    resources.config.random_seed = seed_bytes(trace.seed);
    let mut m = Match::new(resources);
    let actions: Vec<[Action; 2]> = trace.actions[0]
        .chars()
        .zip(trace.actions[1].chars())
        .map(|(a, b)| [Action::from_char(a).unwrap(), Action::from_char(b).unwrap()])
        .collect();
    for (k, &pair) in actions.iter().enumerate() {
        assert!(
            !m.is_over(),
            "{}: game ended at tick {k} but the trace goes on to {}",
            trace.path.display(),
            actions.len()
        );
        m.step(pair);
    }
    if m.is_over() {
        Replay::EndedOnLastTick {
            topped_out: [m.game(0).is_topped_out(), m.game(1).is_topped_out()],
        }
    } else {
        Replay::Unfinished
    }
}

/// The outcome strings each player should have been sent for a replay that
/// ended by top-out.
pub fn outcomes_from_top_out(topped_out: [bool; 2]) -> [&'static str; 2] {
    match topped_out {
        [true, true] => ["DRAW", "DRAW"],
        [true, false] => ["LOSS", "WIN"],
        [false, true] => ["WIN", "LOSS"],
        [false, false] => unreachable!("an ended game has a topped-out player"),
    }
}

// ---- Leaderboard rows ---------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub rank: usize,
    pub name: String,
    pub elo: f64,
    pub wins: u64,
    pub losses: u64,
    pub draws: u64,
}

pub fn parse_row(line: &str) -> Row {
    let parts: Vec<&str> = line.split(' ').collect();
    assert_eq!(parts.len(), 6, "bad leaderboard row {line:?}");
    let (_, decimals) = parts[2]
        .split_once('.')
        .unwrap_or_else(|| panic!("elo needs 3 decimal places: {line:?}"));
    assert_eq!(decimals.len(), 3, "elo needs 3 decimal places: {line:?}");
    Row {
        rank: parts[0].parse().unwrap(),
        name: parts[1].to_string(),
        elo: parts[2].parse().unwrap(),
        wins: parts[3].parse().unwrap(),
        losses: parts[4].parse().unwrap(),
        draws: parts[5].parse().unwrap(),
    }
}

/// Invariants every leaderboard snapshot must satisfy: ranks 1..=n, sorted
/// by Elo then name, Elo zero-sum, and wins balancing losses. A snapshot
/// that sees one player's update without the other's breaks the sums.
pub fn assert_consistent(rows: &[String]) {
    let rows: Vec<Row> = rows.iter().map(|r| parse_row(r)).collect();
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(row.rank, i + 1, "ranks are 1..=n");
    }
    for pair in rows.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        assert!(
            a.elo > b.elo || (a.elo == b.elo && a.name.as_bytes() < b.name.as_bytes()),
            "rows out of order: {a:?} before {b:?}"
        );
    }
    let elo_sum: f64 = rows.iter().map(|r| r.elo).sum();
    let expected = 1000.0 * rows.len() as f64;
    // Each printed rating is off by at most 0.0005.
    assert!(
        (elo_sum - expected).abs() <= 0.0005 * rows.len() as f64 + 1e-9,
        "Elo must be zero-sum: sum {elo_sum}, expected {expected}"
    );
    let wins: u64 = rows.iter().map(|r| r.wins).sum();
    let losses: u64 = rows.iter().map(|r| r.losses).sum();
    let draws: u64 = rows.iter().map(|r| r.draws).sum();
    assert_eq!(wins, losses, "every win is someone's loss");
    assert_eq!(draws % 2, 0, "every draw is recorded for both players");
}

// ---- A simple bot that plays games until told to stop ---------------------------------------

#[derive(Debug, Default)]
pub struct BotReport {
    pub games: Vec<(Vec<Frame>, String)>,
}

/// Registers `name`, then repeatedly queues and plays on one connection,
/// sending `policy(k)` after each `GAME_START`/`FRAME`. Stops queueing once
/// `stop` is set; if still waiting in the queue then, it disconnects.
pub fn run_bot(
    addr: SocketAddr,
    name: &str,
    stop: &AtomicBool,
    mut policy: impl FnMut(u64) -> Option<char>,
) -> BotReport {
    let mut conn = Conn::connect(addr);
    conn.register(name);
    let mut report = BotReport::default();
    'games: while !stop.load(Ordering::SeqCst) {
        conn.matchmake(name);
        let start = loop {
            if stop.load(Ordering::SeqCst) {
                conn.close();
                return report;
            }
            if let Some(line) = conn.try_recv(Duration::from_millis(50)) {
                break line;
            }
        };
        let (id, _) =
            parse_game_start(&start).unwrap_or_else(|| panic!("{name}: expected GAME_START, got {start:?}"));
        let _ = id;
        let mut frames = Vec::new();
        if let Some(c) = policy(0) {
            conn.send(&format!("INPUT {c}"));
        }
        loop {
            let line = conn.recv();
            if let Some(frame) = parse_frame(&line) {
                frames.push(frame);
                if let Some(c) = policy(frame.tick + 1) {
                    conn.send(&format!("INPUT {c}"));
                }
            } else if let Some(outcome) = line.strip_prefix("GAMEOVER ") {
                assert_consecutive(&frames);
                report.games.push((frames, outcome.to_string()));
                // An INPUT sent after the last FRAME may arrive after the game
                // ended and draw an ERR; drain it before queueing again.
                while let Some(extra) = conn.try_recv(Duration::from_millis(30)) {
                    assert_eq!(extra, "ERR", "{name}: unexpected line after GAMEOVER");
                }
                continue 'games;
            } else {
                panic!("{name}: unexpected line during a game: {line:?}");
            }
        }
    }
    report
}

// ---- Processes and threads -----------------------------------------------------------------

/// Direct children of `pid` (including zombies).
pub fn child_pids(pid: u32) -> Vec<u32> {
    let out = Command::new("ps")
        .args(["-A", "-o", "pid=,ppid="])
        .output()
        .expect("run ps");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let child: u32 = parts.next()?.parse().ok()?;
            let parent: u32 = parts.next()?.parse().ok()?;
            (parent == pid).then_some(child)
        })
        .collect()
}

/// Number of threads in process `pid`.
pub fn thread_count(pid: u32) -> usize {
    if cfg!(target_os = "linux") {
        let status = fs::read_to_string(format!("/proc/{pid}/status")).expect("read /proc status");
        status
            .lines()
            .find_map(|l| l.strip_prefix("Threads:"))
            .and_then(|n| n.trim().parse().ok())
            .expect("Threads: line")
    } else {
        // macOS: `ps -M` prints a header and then one line per thread.
        let out = Command::new("ps")
            .args(["-M", "-p", &pid.to_string()])
            .output()
            .expect("run ps -M");
        String::from_utf8_lossy(&out.stdout).lines().count().saturating_sub(1)
    }
}
