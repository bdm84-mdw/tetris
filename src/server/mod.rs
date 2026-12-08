//! `tetris-server` in three concurrency models sharing one [`Lobby`].

pub mod async_mode;
pub mod lobby;
pub mod peer;
pub mod process;
pub mod threads;

use std::fs;
use std::io;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::{Parser, ValueEnum};

use crate::matchmaker::Matchmaker;
use crate::resources::Resources;
pub use lobby::{Lobby, Pairing};

/// How often queued bots are paired.
pub const PAIR_EVERY: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Mode {
    MultiProcess,
    Threads,
    Async,
}

#[derive(Clone, Debug, Parser)]
#[command(name = "tetris-server")]
pub struct Args {
    #[arg(long)]
    pub resources: PathBuf,
    #[arg(long, default_value_t = 7878)]
    pub port: u16,
    #[arg(long, value_enum, default_value_t = Mode::Threads)]
    pub mode: Mode,
    #[arg(long)]
    pub trace_dir: Option<PathBuf>,
    #[arg(long, default_value_t = 18_000)]
    pub max_game_ticks: u64,
    #[arg(long)]
    pub tick_stats: Option<PathBuf>,
    /// Append-only leaderboard journal.
    #[arg(long, default_value = "leaderboard.txt")]
    pub leaderboard: PathBuf,
    /// Pair queued bots in arrival order instead of by Elo (a baseline).
    #[arg(long)]
    pub fifo: bool,
    /// Multi-process internals: run one game on stdin (player 0) and stdout
    /// (player 1), then exit with the result.
    #[arg(long, hide = true, requires = "child_seed")]
    pub child_game: Option<String>,
    #[arg(long, hide = true)]
    pub child_seed: Option<u64>,
}

/// What a game needs, in every mode.
pub struct GameConfig {
    pub resources: Resources,
    pub max_ticks: u64,
    pub trace_dir: Option<PathBuf>,
    pub tick_stats: Option<PathBuf>,
}

impl GameConfig {
    pub fn from_args(args: &Args) -> io::Result<GameConfig> {
        let resources = Resources::load(&args.resources).map_err(io::Error::other)?;
        Ok(GameConfig {
            resources,
            max_ticks: args.max_game_ticks,
            trace_dir: args.trace_dir.clone(),
            tick_stats: args.tick_stats.clone(),
        })
    }
}

/// A finished game's `<id>.txt` files.
pub struct GameFiles {
    pub id: String,
    pub trace: String,
    pub tick_stats: String,
}

impl GameFiles {
    pub fn write(&self, config: &GameConfig) {
        let name = format!("{}.txt", self.id);
        for (dir, text) in [
            (&config.trace_dir, &self.trace),
            (&config.tick_stats, &self.tick_stats),
        ] {
            if let Some(dir) = dir
                && let Err(e) = write_atomically(dir, &name, text)
            {
                eprintln!("cannot write {}: {e}", dir.join(&name).display());
            }
        }
    }
}

/// Readers never see a half-written file.
fn write_atomically(dir: &Path, name: &str, text: &str) -> io::Result<()> {
    let tmp = dir.join(format!(".{name}.tmp"));
    fs::write(&tmp, text)?;
    fs::rename(tmp, dir.join(name))
}

pub fn run(args: Args) -> io::Result<()> {
    let config = GameConfig::from_args(&args)?;
    if let (Some(id), Some(seed)) = (&args.child_game, args.child_seed) {
        process::run_child(&config, id, seed);
    }
    let listener = TcpListener::bind(("0.0.0.0", args.port))?;
    eprintln!("listening on {}", listener.local_addr()?);
    match args.mode {
        Mode::Threads => threads::run(listener, config, open_lobby(&args)?),
        Mode::Async => async_mode::run(listener, config, open_lobby(&args)?),
        Mode::MultiProcess => process::run(listener, &args, open_lobby(&args)?),
    }
}

fn open_lobby<C>(args: &Args) -> io::Result<Lobby<C>> {
    let matchmaker = if args.fifo {
        Matchmaker::fifo()
    } else {
        Matchmaker::new()
    };
    Lobby::open(&args.leaderboard, matchmaker)
}
