//! tetris-server --resources <dir> --port <port> --mode <multi-process|threads|async>
//!               --trace-dir <dir> --max-game-ticks <n> --tick-stats <dir>
//!               --leaderboard <file>
//!
//! Prints `listening on <addr>` to stderr once listening.

use std::process::ExitCode;

use clap::Parser;
use tetris_p6::server::{Args, run};

fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tetris-server: {e}");
            ExitCode::FAILURE
        }
    }
}
