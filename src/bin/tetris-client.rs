//! tetris-client --server <host:port> register --username <name>
//! tetris-client --server <host:port> leaderboard
//! tetris-client --server <host:port> matchmake --username <name> --resources <dir>
//!
//! Exits 0 on success and 1 if the server replies `ERR`. `leaderboard` prints
//! the server's reply lines; `matchmake` plays one game and prints its
//! outcome (`WIN`, `LOSS` or `DRAW`).

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use tetris_p6::bot::GoodBot;
use tetris_p6::client::{Client, ClientError};
use tetris_p6::protocol::{ServerMessage, seed_bytes};
use tetris_p6::resources::Resources;
use tetris_p6::search::SearchConfig;

#[derive(Parser)]
struct Args {
    #[arg(long)]
    server: String,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    Register {
        #[arg(long)]
        username: String,
    },
    Leaderboard,
    Matchmake {
        #[arg(long)]
        username: String,
        #[arg(long)]
        resources: PathBuf,
    },
}

fn main() -> ExitCode {
    let args = Args::parse();
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tetris-client: {e}");
            ExitCode::from(if matches!(e, ClientError::Rejected) {
                1
            } else {
                2
            })
        }
    }
}

fn run(args: Args) -> Result<(), ClientError> {
    let mut client = Client::connect(&args.server)?;
    match args.command {
        Cmd::Register { username } => client.register(&username),
        Cmd::Leaderboard => {
            let rows = client.leaderboard()?;
            print!("{}", ServerMessage::LeaderboardHeader(rows.len()).encode());
            for row in rows {
                print!("{}", ServerMessage::LeaderboardRow(row).encode());
            }
            Ok(())
        }
        Cmd::Matchmake {
            username,
            resources,
        } => {
            let mut resources = Resources::load(&resources)
                .map_err(|e| ClientError::Protocol(format!("bad resources: {e}")))?;
            let game = client.matchmake(&username)?;
            println!("GAME_START {} {}", game.player, game.seed);
            resources.config.random_seed = seed_bytes(game.seed);
            let mut bot = GoodBot::with_resources(resources, SearchConfig::default());
            let record = game.play(&mut bot)?;
            println!("{}", record.outcome.as_str());
            Ok(())
        }
    }
}
