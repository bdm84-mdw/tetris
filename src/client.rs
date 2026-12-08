//! The client side of the protocol. One `Client` is one TCP connection; it can
//! play several games in a row.

use std::fmt;
use std::io::{self, BufRead, BufReader, Write};
use std::net::TcpStream;

use crate::bot::MultiPlayerBot;
use crate::input::Action;
use crate::protocol::{Command, LeaderboardRow, Outcome, ServerMessage};

#[derive(Debug)]
pub enum ClientError {
    Io(io::Error),
    /// The server replied `ERR`.
    Rejected,
    /// The server sent something unexpected, or closed the connection.
    Protocol(String),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClientError::Io(e) => write!(f, "connection error: {e}"),
            ClientError::Rejected => write!(f, "the server replied ERR"),
            ClientError::Protocol(msg) => write!(f, "protocol error: {msg}"),
        }
    }
}

impl std::error::Error for ClientError {}

impl From<io::Error> for ClientError {
    fn from(e: io::Error) -> ClientError {
        ClientError::Io(e)
    }
}

pub struct Client {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
    /// After a game our last `INPUT` may have reached the server after
    /// `GAMEOVER`, earning a stray `ERR`.
    after_game: bool,
}

impl Client {
    pub fn connect(addr: &str) -> Result<Client, ClientError> {
        let writer = TcpStream::connect(addr)?;
        writer.set_nodelay(true)?;
        let reader = BufReader::new(writer.try_clone()?);
        Ok(Client {
            reader,
            writer,
            after_game: false,
        })
    }

    pub fn register(&mut self, username: &str) -> Result<(), ClientError> {
        self.command(Command::Register(username.to_string()))?;
        match self.recv()? {
            ServerMessage::Ok => Ok(()),
            ServerMessage::Err => Err(ClientError::Rejected),
            other => Err(unexpected(other)),
        }
    }

    pub fn leaderboard(&mut self) -> Result<Vec<LeaderboardRow>, ClientError> {
        self.command(Command::Leaderboard)?;
        self.read_leaderboard()
    }

    /// Queues and waits (possibly forever) for `GAME_START`.
    pub fn matchmake(&mut self, username: &str) -> Result<GameConnection<'_>, ClientError> {
        self.command(Command::Matchmake(username.to_string()))?;
        match self.recv()? {
            ServerMessage::Queuing => {}
            ServerMessage::Err => return Err(ClientError::Rejected),
            other => return Err(unexpected(other)),
        }
        match self.recv()? {
            ServerMessage::GameStart { player, seed } => Ok(GameConnection {
                player,
                seed,
                client: self,
            }),
            other => Err(unexpected(other)),
        }
    }

    /// Sends `command`, first skipping any stray `ERR` from the last game:
    /// a `LEADERBOARD` round trip marks where the stray replies end.
    fn command(&mut self, command: Command) -> Result<(), ClientError> {
        if self.after_game {
            self.after_game = false;
            self.send(&Command::Leaderboard)?;
            self.read_leaderboard()?;
        }
        self.send(&command)
    }

    fn read_leaderboard(&mut self) -> Result<Vec<LeaderboardRow>, ClientError> {
        let n = loop {
            match self.recv()? {
                ServerMessage::LeaderboardHeader(n) => break n,
                ServerMessage::Err => {}
                other => return Err(unexpected(other)),
            }
        };
        (0..n)
            .map(|_| match self.recv()? {
                ServerMessage::LeaderboardRow(row) => Ok(row),
                other => Err(unexpected(other)),
            })
            .collect()
    }

    fn send(&mut self, command: &Command) -> Result<(), ClientError> {
        Ok(self.writer.write_all(command.encode().as_bytes())?)
    }

    fn recv(&mut self) -> Result<ServerMessage, ClientError> {
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            return Err(ClientError::Protocol(
                "the server closed the connection".into(),
            ));
        }
        let line = line.trim_end_matches('\n');
        ServerMessage::parse(line)
            .ok_or_else(|| ClientError::Protocol(format!("bad line {line:?}")))
    }
}

fn unexpected(message: ServerMessage) -> ClientError {
    ClientError::Protocol(format!("unexpected {:?}", message.encode().trim_end()))
}

/// A started game. Build the bot from `player` and `seed`, then `play`.
pub struct GameConnection<'a> {
    pub player: usize,
    pub seed: u64,
    client: &'a mut Client,
}

impl GameConnection<'_> {
    /// Sends one `INPUT` after `GAME_START` and after each `FRAME`, and keeps
    /// the bot in sync with the applied actions (its own action first).
    pub fn play<B: MultiPlayerBot>(self, bot: &mut B) -> Result<GameRecord, ClientError> {
        let client = self.client;
        client.after_game = true;
        let mut applied: [Vec<Action>; 2] = [Vec::new(), Vec::new()];
        loop {
            client.send(&Command::Input(bot.get_move().into()))?;
            match client.recv()? {
                ServerMessage::Frame { actions, .. } => {
                    let own = actions[self.player];
                    let other = actions[1 - self.player];
                    bot.update_with(&[own.into(), other.into()]);
                    for (list, action) in applied.iter_mut().zip(actions) {
                        list.push(action);
                    }
                }
                ServerMessage::GameOver(outcome) => return Ok(GameRecord { outcome, applied }),
                other => return Err(unexpected(other)),
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameRecord {
    pub outcome: Outcome,
    /// The applied actions from every `FRAME`, indexed by player (not
    /// reordered for player 1).
    pub applied: [Vec<Action>; 2],
}
