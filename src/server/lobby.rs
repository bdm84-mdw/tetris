//! State shared by every connection: the leaderboard, the matchmaking queue
//! and who is playing. `C` is however a server mode reaches a connection.
//!
//! The leaderboard is persisted as an append-only journal (`R <name>` and
//! `G <p0> <p1> <outcome for p0>` lines) replayed at startup, so each change
//! costs one small write instead of rewriting every bot.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::connection::Route;
use crate::leaderboard::Leaderboard;
use crate::matchmaker::Matchmaker;
use crate::protocol::{Outcome, ServerMessage};
use crate::session::GameEnd;

/// Two queued bots about to play. `names[i]` and `conns[i]` are player `i`.
pub struct Pairing<C> {
    pub id: String,
    pub seed: u64,
    pub names: [String; 2],
    pub conns: [C; 2],
}

pub struct Lobby<C> {
    board: Leaderboard,
    journal: File,
    matchmaker: Matchmaker,
    queued: HashMap<String, C>,
    playing: HashSet<String>,
    run_id: u128,
    games: u64,
}

impl<C> Lobby<C> {
    pub fn open(journal: &Path, matchmaker: Matchmaker) -> io::Result<Lobby<C>> {
        let mut board = Leaderboard::new();
        match fs::read_to_string(journal) {
            Ok(text) => text.lines().for_each(|line| replay(&mut board, line)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        Ok(Lobby {
            board,
            journal: OpenOptions::new().create(true).append(true).open(journal)?,
            matchmaker,
            queued: HashMap::new(),
            playing: HashSet::new(),
            run_id: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
            games: 0,
        })
    }

    /// Answers a control command from `conn`. Returns the reply and whether
    /// `conn` is now queued. `Input` and `Ignore` get an empty reply.
    pub fn command(&mut self, route: Route, conn: C, now: Instant) -> (String, bool) {
        let ok = |yes: bool, msg: ServerMessage| if yes { msg } else { ServerMessage::Err };
        match route {
            Route::Register(name) => {
                let added = self.board.register(&name);
                if added {
                    self.log(&format!("R {name}\n"));
                }
                (ok(added, ServerMessage::Ok).encode(), false)
            }
            Route::Leaderboard => (self.board.render(), false),
            Route::Matchmake(name) => {
                let queued = match self.board.stats(&name) {
                    Some(stats) if !self.playing.contains(&name) => {
                        self.matchmaker.enqueue(&name, stats.elo, now)
                    }
                    _ => false,
                };
                if queued {
                    self.queued.insert(name, conn);
                }
                (ok(queued, ServerMessage::Queuing).encode(), queued)
            }
            Route::ReplyErr => (ServerMessage::Err.encode(), false),
            Route::Input(_) | Route::Ignore => (String::new(), false),
        }
    }

    /// The connection that queued `name` went away.
    pub fn leave(&mut self, name: &str) {
        self.matchmaker.remove(name);
        self.queued.remove(name);
    }

    pub fn pair(&mut self, now: Instant) -> Vec<Pairing<C>> {
        let mut pairings = Vec::new();
        for (a, b) in self.matchmaker.pair(now) {
            let (Some(ca), Some(cb)) = (self.queued.remove(&a), self.queued.remove(&b)) else {
                continue; // unreachable: queued and matchmaker hold the same names
            };
            self.playing.insert(a.clone());
            self.playing.insert(b.clone());
            self.games += 1;
            pairings.push(Pairing {
                id: format!("{}-{}", self.run_id, self.games),
                seed: rand::random(),
                names: [a, b],
                conns: [ca, cb],
            });
        }
        pairings
    }

    /// Records the result (both ratings at once) and frees both names.
    pub fn finish(&mut self, names: &[String; 2], end: GameEnd) {
        let outcome = end.outcome_for(0);
        self.board.record_game(&names[0], &names[1], outcome);
        self.log(&format!(
            "G {} {} {}\n",
            names[0],
            names[1],
            outcome.as_str()
        ));
        self.abandon(names);
    }

    /// Frees both names without recording a result.
    pub fn abandon(&mut self, names: &[String; 2]) {
        for name in names {
            self.playing.remove(name);
        }
    }

    fn log(&mut self, line: &str) {
        // Unbuffered: once written, a crash of this process can't lose it.
        if let Err(e) = self.journal.write_all(line.as_bytes()) {
            eprintln!("cannot write the leaderboard journal: {e}");
        }
    }
}

fn replay(board: &mut Leaderboard, line: &str) {
    let fields: Vec<&str> = line.split(' ').collect();
    match fields.as_slice() {
        ["R", name] => {
            board.register(name);
        }
        ["G", p0, p1, outcome] => {
            let outcome = match *outcome {
                "WIN" => Outcome::Win,
                "LOSS" => Outcome::Loss,
                _ => Outcome::Draw,
            };
            board.record_game(p0, p1, outcome);
        }
        _ => eprintln!("skipping bad journal line {line:?}"),
    }
}
