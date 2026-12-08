# Project 6: Tetris Server — Report

## 1. Design

All three servers share the parts that don't depend on concurrency:

- `protocol` and `connection::route` parse lines and decide what a line means
  in each connection state, so every mode answers malformed input identically.
- `session::GameSession` is one game with no I/O and no clock: two input slots,
  the Project 5 `Match` seeded from the game's `u64` seed, and the trace.
- `server::Lobby` holds the leaderboard, the matchmaking queue and the set of
  names in a game. Every control command goes through it.
- Tick `k` is due at `t_0 + k·T`, anchored on when tick 0 actually fired, so
  one late tick doesn't delay the rest. Tick timestamps go into a
  preallocated `Vec<Instant>` and are formatted only after the game.

Each game runs on the connection that sent `MATCHMAKE`. Reusing it avoids a
handshake and a second socket per game. It also keeps the multi-process mode
simple: the parent passes the sockets it already holds to the game child,
whereas a new connection would need a listener the child can accept on.

**Threads.** There is one thread per connection, which blocks on `read` and
handles its own lines, plus one thread per game and one matchmaker thread
that pairs every 50 ms. The synchronization is three kinds of mutex:

- `Mutex<Lobby>`: the leaderboard and the queue share one lock, so a game's
  result updates both players' ratings and records in one critical section,
  and `LEADERBOARD` renders under the same lock. A reader can never see half
  an update.
- `Mutex<PeerState>` per connection (idle, queued, or playing game X as
  player p).
- `Mutex<GameSession>` per game, which holds the input slots. A connection
  thread submits into it and the game thread ticks it.

Deadlock is avoided with a fixed lock order: a peer's state first, then the
lobby or a session. Nothing holding the lobby or a session takes a peer's
state, and the matchmaker releases the lobby before it starts any games. I
needed no atomics, semaphores or barriers, because every shared decision
(queued? paired? result?) is a read-modify-write of several fields, which a
mutex expresses directly. Threads get 256 KiB stacks instead of the default
2 MiB.

**Async.** This has the same structure with tokio tasks and the same shared
code (`server::peer`). Only the outbox and the sleep differ. Locks are
`std::sync::Mutex`, and none is ever held across an `.await`; clippy's
`await_holding_lock` lint is set to `deny`. Each connection has a writer task
that drains an unbounded channel, so sending never awaits and a reply larger
than the socket buffer still arrives whole. File writes run in
`spawn_blocking`.

**Multi-process.** No threads anywhere. The parent is a single-threaded `mio`
event loop that handles registration, the leaderboard and matchmaking. For
each game it spawns a child (`tetris-server --child-game …`) with player 0's
socket as the child's stdin and player 1's as its stdout. While the child
plays, the parent stops watching both sockets.

The child reports the result through its exit status (0 = player 0 won,
1 = player 1 won, 2 = draw). I chose the exit status over a pipe or a socket
because it arrives atomically with the child's death and can't be half
written. It also needs no extra file descriptor or parsing: the parent learns
the result in the same `waitpid` that reaps the child. When the parent reaps
a child it records the result, marks both connections idle and watches them
again.

The child reads inputs when each tick fires, not when they arrive. This has
the same semantics as the input slot (the first input since the last tick
wins) and needs no event loop in the child.

**Matchmaking.** Queued bots are sorted by Elo and neighbours are paired when
their gap is at most `25 + 25·w` Elo, where `w` is how many seconds the
longer-waiting of the two has queued. After 30 s anyone can be paired with
anyone. Close matches happen straight away; a strong bot's window widens
quickly; nobody waits more than about 30 s if anyone else is queued.

The matchmaker runs every 50 ms under the lobby lock and costs O(n log n) in
the queue length. I didn't parallelise it: the sort is cheap next to the
50 ms period, and splitting the pool would worsen match quality. A
`--fifo` flag swaps in arrival-order pairing as a baseline.

**Leaderboard persistence.** The leaderboard is an append-only journal:
`R <name>` for a registration and `G <p0> <p1> <outcome>` for a game.
Startup replays it, which gives bit-identical ratings. Each change costs one
small unbuffered `write` (survives a crash of the process; tested with
SIGKILL), where rewriting a file of 10k bots after every game would not
scale. A game's line is written before `GAMEOVER` is sent. The Elo update
gives one player `+Δ` and the other `−Δ`, so ratings are zero-sum exactly.

**Fun.** A bot's score rate is `(wins + draws/2) / games`. I define

  fun = 1 − 2 · mean over bots of |score rate − 0.5|

It is 1 when every bot wins half its games and 0 when every game is
one-sided. It rewards exactly what Elo matchmaking aims for. It ignores game
length and comebacks, which would need the traces.

**Which paradigm was easiest?** Threads. Blocking code reads top to bottom,
and the only thinking needed was the lock order. Async was then almost free,
because the logic is shared and only the I/O differs. Multi-process was the
hardest: a hand-written event loop, partial writes and write interest,
passing file descriptors to children, and reaping.

### Robustness

- **Malformed lines outside a game** get `ERR` and the connection stays open.
  Replies come in order, so the client knows exactly which command failed. A
  typo shouldn't cost a bot its connection, its queue spot or a later game,
  and keeping an idle connection open costs almost nothing.
- **Malformed lines during a game** are ignored, and so is anything that
  isn't a valid `INPUT`, so the slot keeps what it had. A reply would be
  interleaved with `FRAME`s and break a client whose loop is paced by
  frames. Treating garbage as `E` or a disconnect would punish a bot for one
  bad line.
- **When not to do this:** for hostile or buggy clients that flood
  garbage, which consume bandwidth and parsing for free. There a server
  should count errors and disconnect or rate-limit. Silently ignoring input
  also hides client bugs during development.
- **Line length:** lines are capped at 256 bytes. A longer line gets one
  `ERR` (or is ignored in a game) and is discarded up to its `\n`, so a
  client that never sends a newline can't grow server memory.
- **Silent clients** cost one blocked thread in threads mode and only a
  socket in the other modes.
- **Unread output:** a peer that stops reading for good is dropped once a
  bounded buffer fills. In threads mode that's a 5 s write timeout. In the
  multi-process parent it's 4 MiB of unsent output. In the game child it's a
  full socket buffer, since the child never blocks on one player.

## 2. Setup

> **GCE — to fill:** zone, the two `c4d-highcpu-2` Debian VMs (server and
> client) on one VPC subnet, `ping` RTT, the number of client VMs, and the
> largest N reached.

The preliminary results below are **local**. Server, sampler and load
generator ran on one MacBook Pro (Apple M4 Pro, 14 cores, 24 GiB, macOS
27). Each run lasted 150 s with N = 100–2000 bots; the matchmaking runs
lasted 600 s with N = 100. These numbers show trends and validate the
tooling. They are not the required GCE measurements, and three things make
them unrepresentative:

- macOS timers coalesce, so a bare sleep loop already wakes about 3.3 ms
  late.
- macOS has no PSS, so multi-process memory is a sum of RSS, which counts
  shared pages once per process.
- tokio starts 14 workers here rather than 2.

## 3. Methodology

**Workload.** `load-generator --bots N` runs N bots as tokio tasks, each
with its own connection. A bot rests for an exponentially distributed time,
queues, plays one game, and repeats. Exponential rests make re-queues a
Poisson process, the usual model for independent users. Games last about
75 s, so the active fraction is `75 / (75 + rest)`. The local runs used a
10 s mean rest and measured 95% active. The default is now 20 s, which
gives about 80%, the target for the GCE runs.

Skill comes from `LightBot`: the Project 5 versus scoring at depth 1, run on
the bot's own task. Bot `i` idles `[0, 4, 10, 20][i mod 4]` ticks before
each piece, giving four tiers of truly different strength. `GoodBot`'s
4-thread search per bot would saturate the client machine long before the
server.

**Measurements.**

- **Tick QoS:** from `--tick-stats`, giving the mean and standard deviation
  of the interval, and the p50, p99 and maximum lateness. Files are sampled
  (3000 games per run) because long runs write millions of lines.
- **Queue time:** measured by the client, from sending `MATCHMAKE` to
  receiving `GAME_START`.
- **Fun:** as defined above, over games after a 60 s warm-up.
- **Memory:** `scripts/measure.sh` sums, over every `tetris-server`
  process, RSS and PSS from `/proc/<pid>/smaps_rollup`. PSS divides shared
  pages (the binary, libc) among the processes that map them. It is the fair
  total for multi-process, where summing RSS counts the shared binary once
  per child. Threads and processes are counted too.
- **CPU:** machine-wide busy % from `/proc/stat` on the server VM, plus
  `pidstat -C tetris-server` (from sysstat) per process.
- **Concurrency:** the number of concurrent games is half the number of bots
  playing, sampled every second by the load generator.

`scripts/analyze.py` reduces each run to one row.

## 4. Results

> **GCE — to fill:** the same table from `analyze.py` for N = 10, 100,
> 500, 1000, 2000, 5000, 7500, 10 000, … in each mode, with PSS, thread
> count and `pidstat` CPU. Plot CPU, memory, p99 lateness and p95 queue
> time against N, one line per mode.

**Local scaling** (150 s per run; concurrent games is the mean over the
run):

| N | mode | games | CPU % | memory (MiB, RSS) | interval mean / sd (µs) | lateness p50 / p99 / max (µs) | queue p95 (ms) |
|---|---|---|---|---|---|---|---|
| 100 | threads | 47 | 6 | 11 | 16 667 / 1705 | 2505 / 4105 / 9624 | 1273 |
| 100 | async | 47 | 12 | 9 | 16 667 / 758 | 1060 / 2524 / 7012 | 1912 |
| 100 | multi-process | 47 | 15 | 131 (48 procs) | 16 667 / 1677 | 2566 / 4095 / 12 777 | 4164 |
| 500 | threads | 234 | 25 | 45 | 16 667 / 1618 | 2025 / 4008 / 11 445 | 640 |
| 500 | async | 234 | 81 | 36 | 16 667 / 762 | 1013 / 2863 / 12 566 | 697 |
| 500 | multi-process | 235 | 92 | 648 (236) | 16 667 / 3099 | 3796 / 7618 / 10 292 | 701 |
| 1000 | threads | 473 | 47 | 87 | 16 667 / 3091 | 3671 / 7506 / 10 404 | 374 |
| 1000 | async | 473 | 205 | 68 | 16 667 / 955 | 1325 / 3602 / 9037 | 383 |
| 1000 | multi-process | 472 | 140 | 1294 (473) | 16 667 / 3089 | 3688 / 7520 / 10 356 | 326 |
| 2000 | threads | 952 | 96 | 169 | 16 667 / 3030 | 3764 / 7531 / 9825 | 377 |
| 2000 | async | 954 | 386 | 133 | 16 667 / 1807 | 1671 / 6804 / 12 420 | 400 |
| 2000 | multi-process | 951 | 289 | 2284 (952) | 16 667 / 2773 | 3334 / 7448 / 56 766 | 495 |

**Local matchmaking** (async, N = 100, 600 s; tiers are ticks idled
before each piece):

| | fun | queue p50 / p95 (ms) | tier 0 / 4 / 10 / 20 score rate | tier 0 / 4 / 10 / 20 mean Elo at end |
|---|---|---|---|---|
| Elo window | 0.45 | 210 / 3942 | 0.90 / 0.55 / 0.30 / 0.10 | 1054 / 1006 / 983 / 956 |
| FIFO | 0.47 | 49 / 4188 | 0.86 / 0.59 / 0.41 / 0.11 | 1039 / 1010 / 990 / 961 |

## 5. Analysis

> **GCE — to fill:** confirm or revise these points from the GCE data,
> including the N at which each mode first misses 60 Hz (p99 lateness
> greater than one period) and why.

- **Tick rate.** No mode lost 60 Hz locally. The mean interval is
  16 667 µs in every run, because ticks are scheduled from `t_0` and never
  drift. Lateness is the OS: about 3 ms is macOS's baseline. Async is
  lowest, probably because tokio sleeps in `kqueue` rather than
  `nanosleep`; I haven't verified this.
  Multi-process had the only large outlier (57 ms at about 950 games), as
  950 processes compete for the scheduler.
- **Memory.** Async is lowest, at about 70 KiB per bot: a task, a socket
  and a channel. Threads use about 90 KiB per bot: a kernel thread and its
  touched stack per connection and per game. Multi-process is the clear
  loser, at about 2.4 MiB RSS per game child. Even counted fairly with PSS
  on Linux, each child is a full address space with its own heap, resources
  and page tables. That cost is fundamental to a process per game.
  - Fix: one child per K games, i.e. a process pool.
- **CPU.** Threads was cheapest here. Async paid for 14 workers parking and
  unparking on 60 tiny wake-ups per game per second; with 2 workers it
  dropped from 260% to 70% for the same load (section 6). On a 2-vCPU VM
  this overhead should mostly disappear, and GCE will show whether async
  then beats threads. Multi-process pays for context switches between
  hundreds of processes and for a `fork`/`exec` per game.
- **Bottleneck.** The game is 0.14 µs per tick. The server's work is the
  four syscalls per game per tick (two reads and two writes) and the
  wake-ups around them. So all three modes scale with games × 60 Hz × the
  syscall cost, and a mode wins by spending less per wake-up, not by doing
  Tetris faster.
  - Further fix: batch one write per tick for all games on a thread
    (`writev`/`io_uring`).
- **Matchmaking.** Locally the data can't tell the two matchmakers apart.
  Games lasted about 2 min, so each bot played only 3.5 games and ratings
  spread just 956–1054. That is far less than the true gap between tiers:
  tier 0 scores 0.90, which Elo prices at about 380 points above the field.
  Until ratings
  converge, which takes about 25 games per bot with K = 32, Elo pairing is
  nearly random, and fun is the same (0.45 against 0.47). The cost is
  already visible: under Elo pairing the strongest tier waited longest
  (median 348 ms against 49 ms under FIFO). The 30-minute GCE runs are
  long enough to show the benefit.

## 6. Optimizations

Each change below was driven by a measurement or a failure:

- **Leaderboard journal instead of rewriting a JSON file per game.** This is
  O(1) per game instead of O(bots).
- **Tick schedule anchored on tick 0.** A first version scheduled from
  `GAME_START` and reported a false drift of −3 ms whenever tick 0 woke
  late.
- **Tokio worker count.** On my 14-core laptop the async server used 260%
  CPU for about 480 games. A profile showed the time going to `recvfrom`,
  `sendto`, and worker park/unpark (`__psynch_cvwait`, `__psynch_mutexwait`).
  With `TOKIO_WORKER_THREADS=2`, matching the 2 vCPUs of the GCE VM, the
  same load took 70%. Many workers each woke for tiny tasks.
- **Things that didn't help, and were reverted.**
  - One shared 60 Hz clock (a `watch` channel) instead of a timer per game.
    The profile had pointed at tokio's timer lock, but CPU didn't change.
  - Writing frames directly with `try_write` instead of a writer task. That
    gave no CPU gain, and it truncated large `LEADERBOARD` replies. A test now
    covers this with 20k bots.
- **Memory.**
  - Threads: 256 KiB stacks. Stacks are address space and touched pages are
    small, so this mostly matters for virtual memory and `ulimit`s.
  - Tick timestamps are stored as `Instant`s and formatted once.
  - The game itself costs 0.14 µs per tick (`examples/tick_cost.rs`), so
    nearly all server CPU is networking and scheduling, not Tetris.

## 7. Multiplayer bot

`tetris-client` uses my Project 5 `good-bot`, unchanged: a depth-2 search
on 4 threads with garbage-aware scoring, seeded from the game's seed. It
plays from `FRAME` messages with its own action first.

The load generator uses `LightBot` (section 3), whose tiers were chosen to
differ in real strength.

- **Do stronger bots always win?** No, but they win most of the time. The
  strongest tier scored 0.86–0.90 against a mixed field, and the weakest
  0.10. About 21–24% of games were draws at the 5-minute limit, mostly
  between strong bots.
- **Is Elo a good fit for Tetris?** It is reasonable, since skill is
  roughly one-dimensional and transitive. Its weaknesses:
  - A fixed K = 32 converges slowly from 1000 and stays noisy afterwards.
    Glicko or TrueSkill would track uncertainty and move new bots faster.
  - Draws at the time limit say little about skill, yet count as
    half-wins.
  - Results depend on the seed, which is shared by both players and so
    is fair, but it adds variance that Elo attributes to skill.

## 8. Conclusion

> **GCE — to fill:** revisit this with the GCE limits for each mode.

**For a million concurrent clients, I would choose async** (or an
equivalent event loop).

- **Memory decides it.** A million connections at tens of KiB each is tens
  of GiB as tasks. As threads it is a million kernel threads, beyond
  default limits and with scheduler cost. As processes it is impossible on
  one machine.
- **Still not one machine.** No paradigm fits a million clients on one VM,
  so the real design is many game servers behind one matchmaking and
  leaderboard service. Inside each game server, async gives the most games
  per byte. Threads remain a fine choice up to a few thousand connections,
  and they were the simplest to write.
- **With UDP and real netcode** (rollback, interpolation, unreliable
  messages) the server still mostly waits on I/O and timers, so async
  still fits. Per-tick work grows, so I would add a fixed pool of
  simulation threads fed by the async front end.
- **If the server ran its own bots,** the work becomes CPU-bound search.
  That belongs on a thread pool or in separate processes, which also
  isolate a crashing or runaway bot, never on async workers. Processes per
  bot (or per batch of bots) become attractive again.
- **More regions** need a server fleet per region, because players need low
  RTT. That raises:
  - which region hosts a cross-region match, and whether that's fair to
    the remote player;
  - a global leaderboard updated from many regions, needing one owner per
    player or conflict-free merges, since both players' ratings must
    still change atomically across regions;
  - per-region queues, which are smaller and slower to match;
  - clock and tick fairness, data residency, and failover when a region
    goes down mid-game.

## Appendix: reproducing the experiments

```sh
cargo build --release
# Server VM (also: ulimit -n 1048576; sysctl net.core.somaxconn=4096)
target/release/tetris-server --resources resources --port 7878 --mode async \
  --trace-dir run/traces --tick-stats run/ticks --leaderboard run/leaderboard.txt &
scripts/measure.sh run/measure.csv 5 &   # and: pidstat -C tetris-server 5
# Client VM (default: 20 s mean rest, 30 min)
target/release/load-generator --server <server-ip>:7878 --resources resources \
  --bots 1000 --out loadgen
# Copy loadgen/ into run/, then:
python3 scripts/analyze.py run --header
```

`scripts/run-local.sh <mode> <bots> <seconds>` does the same on one machine.
