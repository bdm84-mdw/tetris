//! load-generator --server <host:port> --resources <dir> --bots <N>
//!
//! Runs N bots concurrently as tokio tasks, one connection each. A bot rests
//! for an exponentially distributed time, queues, plays one game with a
//! `LightBot` of its skill tier, and repeats. Writes `games.csv` (one row
//! per game seen by a bot) and `activity.csv` (bots queued/playing per
//! second) to `--out`.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use clap::Parser;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::mpsc;

use tetris_p6::bot::{LightBot, MultiPlayerBot};
use tetris_p6::protocol::{Command, ServerMessage, seed_bytes};
use tetris_p6::resources::Resources;

#[derive(Parser)]
struct Args {
    #[arg(long)]
    server: String,
    #[arg(long)]
    resources: PathBuf,
    #[arg(long)]
    bots: usize,
    /// Seconds to run.
    #[arg(long, default_value_t = 1800)]
    duration: u64,
    /// Mean rest between games, in seconds (exponential). 0 = requeue at once.
    #[arg(long, default_value_t = 20.0)]
    rest: f64,
    /// Skill tiers: ticks each bot idles before a piece. Bot i gets tier i % len.
    #[arg(long, value_delimiter = ',', default_value = "0,4,10,20")]
    tiers: Vec<u32>,
    /// Username prefix; use a different one on each client machine.
    #[arg(long, default_value = "lg")]
    prefix: String,
    #[arg(long, default_value = "loadgen-out")]
    out: PathBuf,
}

struct Game {
    bot: String,
    tier: u32,
    /// Seconds since the run started.
    at: f64,
    queue_ms: u128,
    game_ms: u128,
    ticks: u64,
    outcome: String,
}

#[derive(Default)]
struct Counts {
    queued: AtomicUsize,
    playing: AtomicUsize,
    connected: AtomicUsize,
}

struct Ctx {
    args: Args,
    resources: Resources,
    counts: Counts,
    start: Instant,
    games: mpsc::UnboundedSender<Game>,
}

fn main() -> io::Result<()> {
    let args = Args::parse();
    let resources = Resources::load(&args.resources).map_err(io::Error::other)?;
    fs::create_dir_all(&args.out)?;
    tokio::runtime::Runtime::new()?.block_on(run(args, resources))
}

async fn run(args: Args, resources: Resources) -> io::Result<()> {
    let mut games_csv = File::create(args.out.join("games.csv"))?;
    writeln!(games_csv, "bot,tier,at_s,queue_ms,game_ms,ticks,outcome")?;
    let mut activity_csv = File::create(args.out.join("activity.csv"))?;
    writeln!(activity_csv, "t_s,connected,queued,playing")?;

    let (tx, mut rx) = mpsc::unbounded_channel();
    let deadline = Duration::from_secs(args.duration);
    let ctx = Arc::new(Ctx {
        args,
        resources,
        counts: Counts::default(),
        start: Instant::now(),
        games: tx,
    });
    for i in 0..ctx.args.bots {
        let ctx = Arc::clone(&ctx);
        tokio::spawn(async move {
            if let Err(e) = bot(&ctx, i).await {
                eprintln!("bot {i}: {e}");
            }
        });
    }

    let mut second = tokio::time::interval(Duration::from_secs(1));
    while ctx.start.elapsed() < deadline {
        second.tick().await;
        let c = &ctx.counts;
        writeln!(
            activity_csv,
            "{},{},{},{}",
            ctx.start.elapsed().as_secs(),
            c.connected.load(Relaxed),
            c.queued.load(Relaxed),
            c.playing.load(Relaxed)
        )?;
        while let Ok(g) = rx.try_recv() {
            writeln!(
                games_csv,
                "{},{},{:.1},{},{},{},{}",
                g.bot, g.tier, g.at, g.queue_ms, g.game_ms, g.ticks, g.outcome
            )?;
        }
    }
    Ok(())
}

fn exponential(mean: f64) -> Duration {
    Duration::from_secs_f64(-mean * (1.0 - rand::random::<f64>()).ln())
}

struct Conn {
    lines: Lines<BufReader<OwnedReadHalf>>,
    writer: OwnedWriteHalf,
}

impl Conn {
    async fn send(&mut self, command: Command) -> io::Result<()> {
        self.writer.write_all(command.encode().as_bytes()).await
    }

    async fn recv(&mut self) -> io::Result<ServerMessage> {
        let line = self
            .lines
            .next_line()
            .await?
            .ok_or(io::ErrorKind::UnexpectedEof)?;
        ServerMessage::parse(&line).ok_or_else(|| io::Error::other(format!("bad line {line:?}")))
    }
}

/// Connects and registers. An `ERR` just means an earlier run registered
/// the name. Retries, since a burst of connects can overflow the server's
/// accept backlog.
async fn connect(ctx: &Ctx, name: &str) -> io::Result<Conn> {
    let mut attempt = 0;
    loop {
        let result = async {
            let stream = TcpStream::connect(&ctx.args.server).await?;
            stream.set_nodelay(true)?;
            let (reader, writer) = stream.into_split();
            let mut conn = Conn {
                lines: BufReader::new(reader).lines(),
                writer,
            };
            conn.send(Command::Register(name.to_string())).await?;
            conn.recv().await?;
            Ok(conn)
        };
        match result.await {
            Ok(conn) => return Ok(conn),
            Err(e) if attempt == 5 => return Err(e),
            Err(_) => attempt += 1,
        }
        tokio::time::sleep(Duration::from_secs_f64(
            rand::random::<f64>() * attempt as f64,
        ))
        .await;
    }
}

async fn bot(ctx: &Ctx, i: usize) -> io::Result<()> {
    let name = format!("{}{i}", ctx.args.prefix);
    let tier = ctx.args.tiers[i % ctx.args.tiers.len()];
    let mut conn = connect(ctx, &name).await?;
    ctx.counts.connected.fetch_add(1, Relaxed);

    // Spread the first arrivals over one mean rest.
    tokio::time::sleep(Duration::from_secs_f64(
        rand::random::<f64>() * ctx.args.rest,
    ))
    .await;
    loop {
        conn.send(Command::Matchmake(name.clone())).await?;
        let queued_at = Instant::now();
        ctx.counts.queued.fetch_add(1, Relaxed);
        let started = await_start(&mut conn).await;
        ctx.counts.queued.fetch_sub(1, Relaxed);
        let Some((player, seed)) = started? else {
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue; // rejected; try again
        };
        let queue_ms = queued_at.elapsed().as_millis();

        ctx.counts.playing.fetch_add(1, Relaxed);
        let game_start = Instant::now();
        let played = play(&mut conn, ctx, player, seed, tier).await;
        ctx.counts.playing.fetch_sub(1, Relaxed);
        let (ticks, outcome) = played?;
        let _ = ctx.games.send(Game {
            bot: name.clone(),
            tier,
            at: ctx.start.elapsed().as_secs_f64(),
            queue_ms,
            game_ms: game_start.elapsed().as_millis(),
            ticks,
            outcome,
        });
        if ctx.args.rest > 0.0 {
            tokio::time::sleep(exponential(ctx.args.rest)).await;
        }
    }
}

/// `None` if the server rejected `MATCHMAKE`. The first reply may be a stray
/// `ERR` for an `INPUT` that arrived after the last `GAMEOVER`; a real
/// rejection is an `ERR` with nothing after it.
async fn await_start(conn: &mut Conn) -> io::Result<Option<(usize, u64)>> {
    let mut reply = conn.recv().await?;
    if reply == ServerMessage::Err {
        match tokio::time::timeout(Duration::from_secs(2), conn.recv()).await {
            Ok(next) => reply = next?,
            Err(_) => return Ok(None),
        }
    }
    match reply {
        ServerMessage::Queuing => {}
        ServerMessage::Err => return Ok(None),
        other => return Err(io::Error::other(format!("expected QUEUING, got {other:?}"))),
    }
    match conn.recv().await? {
        ServerMessage::GameStart { player, seed } => Ok(Some((player, seed))),
        other => Err(io::Error::other(format!(
            "expected GAME_START, got {other:?}"
        ))),
    }
}

async fn play(
    conn: &mut Conn,
    ctx: &Ctx,
    player: usize,
    seed: u64,
    tier: u32,
) -> io::Result<(u64, String)> {
    let mut resources = ctx.resources.clone();
    resources.config.random_seed = seed_bytes(seed);
    let mut bot = LightBot::with_resources(resources, tier);
    let mut ticks = 0;
    loop {
        conn.send(Command::Input(bot.get_move().into())).await?;
        match conn.recv().await? {
            ServerMessage::Frame { actions, .. } => {
                bot.update_with(&[actions[player].into(), actions[1 - player].into()]);
                ticks += 1;
            }
            ServerMessage::GameOver(outcome) => return Ok((ticks, outcome.as_str().to_string())),
            other => return Err(io::Error::other(format!("unexpected {other:?} in a game"))),
        }
    }
}
