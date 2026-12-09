//! The client library against a scripted fake server, so each protocol step
//! (and each misbehaving server) can be set up exactly.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use tetris_p6::bot::{MultiPlayerBot, TetrisAction};
use tetris_p6::client::{Client, GameRecord};
use tetris_p6::input::Action::*;
use tetris_p6::protocol::Outcome;

// ---- A scripted server ------------------------------------------------------------

struct Script {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
}

impl Script {
    fn send(&mut self, line: &str) {
        self.writer.write_all(format!("{line}\n").as_bytes()).unwrap();
    }

    fn send_raw(&mut self, bytes: &[u8]) {
        self.writer.write_all(bytes).unwrap();
    }

    /// The client's next line, or `None` if it closed the connection.
    fn recv(&mut self) -> Option<String> {
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => {
                assert!(line.ends_with('\n'), "client lines end in \\n: {line:?}");
                Some(line.trim_end_matches('\n').to_string())
            }
        }
    }

    fn expect(&mut self, expected: &str) {
        assert_eq!(self.recv().as_deref(), Some(expected));
    }

    /// Everything the client sends until it closes the connection.
    fn rest(&mut self) -> Vec<String> {
        std::iter::from_fn(|| self.recv()).collect()
    }
}

/// Serves one connection with `script`; returns the address and a handle that
/// yields the script's result.
fn fake_server<T: Send + 'static>(
    script: impl FnOnce(&mut Script) -> T + Send + 'static,
) -> (String, JoinHandle<T>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let handle = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut s = Script {
            reader: BufReader::new(stream.try_clone().unwrap()),
            writer: stream,
        };
        script(&mut s)
    });
    (addr, handle)
}

// ---- A bot that records what it is told ---------------------------------------------

struct RecordingBot {
    plays: TetrisAction,
    updates: Vec<Vec<TetrisAction>>,
}

impl RecordingBot {
    fn playing(action: TetrisAction) -> RecordingBot {
        RecordingBot {
            plays: action,
            updates: Vec::new(),
        }
    }
}

impl MultiPlayerBot for RecordingBot {
    fn new(_config: &Path) -> RecordingBot {
        RecordingBot::playing(TetrisAction::E)
    }

    fn get_move(&self) -> TetrisAction {
        self.plays
    }

    fn update_with(&mut self, p_actions: &[TetrisAction]) {
        self.updates.push(p_actions.to_vec());
    }
}

// ---- Control commands ----------------------------------------------------------------

#[test]
fn matchmake_waits_for_game_start() {
    let (addr, server) = fake_server(|s| {
        s.expect("MATCHMAKE alice");
        s.send("QUEUING");
        thread::sleep(Duration::from_millis(200));
        s.send_raw(b"GAME_START 1 18446744073709551615\r\n");
    });
    let mut client = Client::connect(&addr).unwrap();
    let game = client.matchmake("alice").unwrap();
    assert_eq!((game.player, game.seed), (1, u64::MAX));
    server.join().unwrap();
}

// ---- Playing -----------------------------------------------------------------------------

/// Plays the scripted game: GAME_START, then each frame after the client's
/// input, then GAMEOVER. Returns what the server received.
fn scripted_game(player: usize, frames: &'static [&'static str], over: &'static str) -> (String, JoinHandle<Vec<String>>) {
    fake_server(move |s| {
        s.expect("MATCHMAKE alice");
        s.send("QUEUING");
        s.send(&format!("GAME_START {player} 7"));
        let mut received = Vec::new();
        for frame in frames {
            received.push(s.recv().expect("an INPUT before each frame"));
            s.send(frame);
        }
        received.push(s.recv().expect("an INPUT after the last frame"));
        s.send(over);
        received.extend(s.rest());
        received
    })
}

#[test]
fn player_one_gets_its_own_action_first() {
    use TetrisAction::*;
    let (addr, server) = scripted_game(1, &["FRAME 0 L R", "FRAME 1 E H"], "GAMEOVER WIN");
    let mut bot = RecordingBot::playing(C);
    let mut client = Client::connect(&addr).unwrap();
    let record = client.matchmake("alice").unwrap().play(&mut bot).unwrap();
    drop(client);

    assert_eq!(bot.updates, [vec![R, L], vec![H, E]]);
    assert_eq!(
        record,
        GameRecord {
            outcome: Outcome::Win,
            applied: [vec![Left, Nothing], vec![Right, HardDrop]],
        }
    );
    let received = server.join().unwrap();
    assert_eq!(received, ["INPUT C", "INPUT C", "INPUT C"]);
}

#[test]
fn player_zero_keeps_frame_order() {
    use TetrisAction::*;
    let (addr, server) = scripted_game(0, &["FRAME 0 L R", "FRAME 1 E H"], "GAMEOVER LOSS");
    let mut bot = RecordingBot::playing(W);
    let mut client = Client::connect(&addr).unwrap();
    let record = client.matchmake("alice").unwrap().play(&mut bot).unwrap();
    drop(client);

    assert_eq!(bot.updates, [vec![L, R], vec![E, H]]);
    assert_eq!(record.outcome, Outcome::Loss);
    assert_eq!(server.join().unwrap(), ["INPUT W", "INPUT W", "INPUT W"]);
}

#[test]
fn server_closing_mid_game_is_an_error() {
    let (addr, server) = fake_server(|s| {
        s.expect("MATCHMAKE alice");
        s.send("QUEUING");
        s.send("GAME_START 0 7");
        s.send("FRAME 0 E E");
        // Drop the connection without GAMEOVER.
    });
    let mut client = Client::connect(&addr).unwrap();
    let game = client.matchmake("alice").unwrap();
    server.join().unwrap();
    let result = game.play(&mut RecordingBot::playing(TetrisAction::E));
    assert!(result.is_err(), "{result:?}");
}
