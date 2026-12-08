//! The wire protocol: one ASCII line per message, fields separated by spaces.
//!
//! Parsing is strict about verbs (case-sensitive) and field counts, and
//! lenient about whitespace: a trailing `\r` and repeated spaces between
//! fields are accepted. Anything else is malformed and parses to `None`.

use crate::input::Action;

/// Longest line (excluding the `\n`) the server buffers. A longer line is
/// malformed, so a client that never sends `\n` can't grow server memory.
pub const MAX_LINE_LEN: usize = 256;

pub const MAX_USERNAME_LEN: usize = 32;

/// Client-to-server commands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Register(String),
    Leaderboard,
    Matchmake(String),
    Input(Action),
}

impl Command {
    /// `line` excludes the trailing `\n`. Returns `None` if malformed,
    /// including an invalid username.
    pub fn parse(line: &str) -> Option<Command> {
        let command = match fields(line).as_slice() {
            ["REGISTER", name] => Command::Register(name.to_string()),
            ["LEADERBOARD"] => Command::Leaderboard,
            ["MATCHMAKE", name] => Command::Matchmake(name.to_string()),
            ["INPUT", action] => Command::Input(parse_action(action)?),
            _ => return None,
        };
        match &command {
            Command::Register(name) | Command::Matchmake(name) if !valid_username(name) => None,
            _ => Some(command),
        }
    }

    /// The line to send, including the trailing `\n`.
    pub fn encode(&self) -> String {
        match self {
            Command::Register(name) => format!("REGISTER {name}\n"),
            Command::Leaderboard => "LEADERBOARD\n".to_string(),
            Command::Matchmake(name) => format!("MATCHMAKE {name}\n"),
            Command::Input(action) => format!("INPUT {}\n", action.to_char()),
        }
    }
}

/// 1 to 32 printable ASCII characters (no spaces or control characters).
pub fn valid_username(name: &str) -> bool {
    (1..=MAX_USERNAME_LEN).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_graphic())
}

/// Space-separated fields, ignoring a trailing `\r` and empty fields.
fn fields(line: &str) -> Vec<&str> {
    line.trim_end_matches('\r')
        .split(' ')
        .filter(|f| !f.is_empty())
        .collect()
}

fn parse_action(field: &str) -> Option<Action> {
    let mut chars = field.chars();
    let action = Action::from_char(chars.next()?)?;
    chars.next().is_none().then_some(action)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Outcome {
    Win,
    Loss,
    Draw,
}

impl Outcome {
    /// `WIN`, `LOSS` or `DRAW`.
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Win => "WIN",
            Outcome::Loss => "LOSS",
            Outcome::Draw => "DRAW",
        }
    }

    fn parse(s: &str) -> Option<Outcome> {
        [Outcome::Win, Outcome::Loss, Outcome::Draw]
            .into_iter()
            .find(|o| o.as_str() == s)
    }

    /// The opponent's outcome.
    pub fn opposite(self) -> Outcome {
        match self {
            Outcome::Win => Outcome::Loss,
            Outcome::Loss => Outcome::Win,
            Outcome::Draw => Outcome::Draw,
        }
    }
}

/// One `LEADERBOARD` row: `<rank> <username> <elo> <wins> <losses> <draws>`.
#[derive(Clone, Debug, PartialEq)]
pub struct LeaderboardRow {
    pub rank: usize,
    pub username: String,
    pub elo: f64,
    pub wins: u64,
    pub losses: u64,
    pub draws: u64,
}

/// Server-to-client lines. A leaderboard reply is a `LeaderboardHeader`
/// followed by that many `LeaderboardRow` lines.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerMessage {
    Ok,
    Err,
    Queuing,
    GameStart { player: usize, seed: u64 },
    Frame { tick: u64, actions: [Action; 2] },
    GameOver(Outcome),
    LeaderboardHeader(usize),
    LeaderboardRow(LeaderboardRow),
}

impl ServerMessage {
    /// The line to send, including the trailing `\n`. Elo is printed with
    /// exactly three decimal places.
    pub fn encode(&self) -> String {
        match self {
            ServerMessage::Ok => "OK\n".to_string(),
            ServerMessage::Err => "ERR\n".to_string(),
            ServerMessage::Queuing => "QUEUING\n".to_string(),
            ServerMessage::GameStart { player, seed } => format!("GAME_START {player} {seed}\n"),
            ServerMessage::Frame {
                tick,
                actions: [a, b],
            } => {
                format!("FRAME {tick} {} {}\n", a.to_char(), b.to_char())
            }
            ServerMessage::GameOver(outcome) => format!("GAMEOVER {}\n", outcome.as_str()),
            ServerMessage::LeaderboardHeader(n) => format!("LEADERBOARD {n}\n"),
            ServerMessage::LeaderboardRow(r) => format!(
                "{} {} {:.3} {} {} {}\n",
                r.rank, r.username, r.elo, r.wins, r.losses, r.draws
            ),
        }
    }

    /// `line` excludes the trailing `\n`. Elo may have any number of decimal
    /// places (another server may format it differently).
    pub fn parse(line: &str) -> Option<ServerMessage> {
        Some(match fields(line).as_slice() {
            ["OK"] => ServerMessage::Ok,
            ["ERR"] => ServerMessage::Err,
            ["QUEUING"] => ServerMessage::Queuing,
            ["GAME_START", player @ ("0" | "1"), seed] => ServerMessage::GameStart {
                player: player.parse().ok()?,
                seed: seed.parse().ok()?,
            },
            ["FRAME", tick, a, b] => ServerMessage::Frame {
                tick: tick.parse().ok()?,
                actions: [parse_action(a)?, parse_action(b)?],
            },
            ["GAMEOVER", outcome] => ServerMessage::GameOver(Outcome::parse(outcome)?),
            ["LEADERBOARD", n] => ServerMessage::LeaderboardHeader(n.parse().ok()?),
            [rank, username, elo, wins, losses, draws] => {
                ServerMessage::LeaderboardRow(LeaderboardRow {
                    rank: rank.parse().ok()?,
                    username: username.to_string(),
                    elo: elo.parse().ok()?,
                    wins: wins.parse().ok()?,
                    losses: losses.parse().ok()?,
                    draws: draws.parse().ok()?,
                })
            }
            _ => return None,
        })
    }
}

/// The 16-byte RNG seed for a game's `u64` seed, derived exactly like
/// `rand_core::SeedableRng::seed_from_u64` (four PCG32 outputs). Implemented
/// here so a rand upgrade can't change it.
pub fn seed_bytes(mut seed: u64) -> [u8; 16] {
    const MUL: u64 = 0x5851_F42D_4C95_7F2D;
    const INC: u64 = 0xA176_54E4_6FBE_17F3;
    let mut bytes = [0; 16];
    for chunk in bytes.chunks_mut(4) {
        seed = seed.wrapping_mul(MUL).wrapping_add(INC);
        let xorshifted = (((seed >> 18) ^ seed) >> 27) as u32;
        let rot = (seed >> 59) as u32;
        chunk.copy_from_slice(&xorshifted.rotate_right(rot).to_le_bytes());
    }
    bytes
}
