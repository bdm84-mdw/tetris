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
  full socket buffer, since the child never blocks on one player. The async
  server has no such bound, which the GCE runs exposed (section 5).

## 2. Setup

**Google Cloud.** Two VMs in zone `us-central1-a`, both `c4d-highcpu-2`
(2 vCPUs, 3 GB RAM) running Debian 12 (Linux 6.1), on one VPC subnet:

- `tetris-server` (10.0.0.3) runs the server, `scripts/measure.sh` and
  `pidstat`.
- `tetris-client` (10.0.0.4) runs the load generator. It is the **only
  client VM**; every bot runs on it.
- `ping` from client to server: 0.186 ms average RTT (min 0.088, max
  0.924 ms over 10 packets), negligible next to a 16.7 ms tick.
- Release builds with Rust 1.100. `ulimit -n 1048576` on both VMs. Tokio
  uses its default of one worker per vCPU, i.e. 2.

`scripts/experiment.sh` drove everything from the client VM, starting the
server over ssh for each run:

1. **Probe:** 3-minute runs with no rest, N = 500, 1000, 2000, … per mode,
   until a run fails a health check: p99 tick lateness over one period, more
   than 1% of bots failing, or the client's CPU over 90%.
2. **Measure:** 30-minute runs at N = 10, 100, 500, 1000 and 2000 (twice
   the last N that passed the probe), every mode at one N before the next
   N, plus `async --fifo` at N = 100 for the matchmaking comparison. That is
   16 runs, about 8 hours.

**Largest N.** The largest N that ran cleanly is **1000 bots (about 450
concurrent games) in every mode**. That limit is the client VM's, not the
server's. In the N = 1000 probes the server used at most 35% of its CPU,
with p99 tick lateness of 107–111 µs (threads, multi-process) and 2.0 ms
(async), while the client was already at 59–73%. At N = 2000 the client's
CPU reached 100% in all three probes. The 30-minute
N = 2000 runs then failed on the client side (section 4). So the server
limits in this report are lower bounds; a fair test of where each mode
breaks needs more or larger client VMs.

**Local runs.** Section 4 also keeps the earlier local runs. Server,
sampler and load generator ran on one MacBook Pro (Apple M4 Pro, 14 cores,
24 GiB, macOS 27). Each run lasted 150 s with N = 100–2000 bots; the
matchmaking runs lasted 600 s with N = 100. They validated the tooling, and
three things make them unrepresentative:

- macOS timers coalesce, so a bare sleep loop already wakes about 3.3 ms
  late.
- macOS has no PSS, so multi-process memory is a sum of RSS, which counts
  shared pages once per process.
- tokio starts 14 workers here rather than 2.

## 3. Methodology

**Workload.** `load-generator --bots N` runs N bots as tokio tasks, each
with its own connection. A bot rests for an exponentially distributed time,
queues, plays one game, and repeats. Exponential rests make re-queues a
Poisson process, the usual model for independent users. The active
fraction is `game / (game + rest)`. The local runs used a 10 s mean rest
and measured 95% active. The GCE runs used a 20 s mean rest, aiming at
about 80%; but there games lasted 120–190 s rather than 75 s, so they
measured 88–91% active. The local 75 s was biased low, since a 150 s run
only records games shorter than 150 s. Games also got longer as N grew and
matches got closer (section 5).

Skill comes from `LightBot`: the Project 5 versus scoring at depth 1, run on
the bot's own task. Bot `i` idles `[0, 4, 10, 20][i mod 4]` ticks before
each piece, giving four tiers of truly different strength. `GoodBot`'s
4-thread search per bot would saturate the client machine long before the
server.

**Measurements.**

- **Tick QoS:** from `--tick-stats`, giving the mean and standard deviation
  of the interval, and the p50, p99 and maximum lateness. Files are sampled
  because long runs write millions of lines: on GCE the driver keeps every
  (N/500)-th game's file, and `analyze.py` reads at most 3000 of them.
- **Queue time:** measured by the client, from sending `MATCHMAKE` to
  receiving `GAME_START`.
- **Fun:** as defined above, over games after a 60 s warm-up.
- **Memory:** `scripts/measure.sh` sums, over every `tetris-server`
  process, RSS and PSS from `/proc/<pid>/smaps_rollup`. PSS divides shared
  pages (the binary, libc) among the processes that map them. It is the fair
  total for multi-process, where summing RSS counts the shared binary once
  per child. Threads and processes are counted too.
- **CPU:** machine-wide busy % from `/proc/stat` on the server VM (100% =
  both vCPUs), plus `pidstat -C tetris-server` (from sysstat), summed over
  the server's processes (100% = one vCPU). `pidstat` misses game children
  that exit between its 5 s samples, and the kernel's fork/exec work, so
  for multi-process the machine-wide figure is the fairer one.
- **Client CPU:** machine-wide busy % on the client VM, to tell a saturated
  client from a saturated server.
- **Concurrency:** the number of concurrent games is half the number of bots
  playing, sampled every second by the load generator.

`scripts/analyze.py` reduces each run to one row, ignoring the first 60 s
as warm-up. `scripts/plots.py` draws the figures.

## 4. Results

### GCE

All runs lasted 30 minutes. Values are means over the run after a 60 s
warm-up, except the N = 1000 rows (see the note below the tables).

![Server CPU, memory, p99 tick lateness and p95 queue time against N, one line per mode](figures/scaling.png)

**Server cost.** CPU % is machine-wide on the 2-vCPU server VM (100% = both
vCPUs); `pidstat` is summed over the server's processes (100% = one vCPU).

| N | mode | games | concurrent games | CPU % | `pidstat` % | PSS (RSS) MiB | threads | processes |
|---|---|---|---|---|---|---|---|---|
| 10 | threads | 59 | 4 | 0.4 | 0.4 | 4.8 (4.4) | 16 | 1 |
| 10 | async | 58 | 4 | 0.4 | 0.6 | 3.9 (3.5) | 3 | 1 |
| 10 | multi-process | 55 | 4 | 0.3 | 0.2 | 3.4 (13.9) | 5 | 5 |
| 100 | threads | 494 | 44 | 1.9 | 2.8 | 21.8 (22.1) | 146 | 1 |
| 100 | async | 475 | 44 | 1.2 | 2.8 | 18.4 (20.0) | 4 | 1 |
| 100 | multi-process | 482 | 44 | 2.1 | 2.4 | 17.4 (116.4) | 45 | 45 |
| 500 | threads | 2111 | 226 | 8.4 | 16.7 | 82.6 (78.1) | 728 | 1 |
| 500 | async | 2085 | 226 | 6.0 | 13.5 | 77.8 (79.4) | 5 | 1 |
| 500 | multi-process | 2142 | 225 | 13.0 | 15.7 | 77.8 (595.5) | 226 | 226 |
| 1000* | threads | 1847 | 452 | 23.3 | 40.5 | 145.5 (127.5) | 1454 | 1 |
| 1000* | async | 1833 | 451 | 17.6 | 26.1 | 130.3 (131.6) | 5 | 1 |
| 1000* | multi-process | 1833 | 450 | 28.9 | 38.0 | 150.8 (1184.2) | 450 | 451 |

**Quality of service.** The mean tick interval was 16 666 µs in every run.

| N | mode | interval sd (µs) | lateness p50 / p99 / max (µs) | queue p50 / p95 (ms) | fun | mean game (s) |
|---|---|---|---|---|---|---|
| 10 | threads | 9 | 55 / 69 / 1023 | 1304 / 29 526 | 0.50 | 121 |
| 10 | async | 675 | 1052 / 1940 / 4506 | 1812 / 20 499 | 0.43 | 126 |
| 10 | multi-process | 11 | 55 / 66 / 1265 | 1047 / 25 180 | 0.46 | 134 |
| 100 | threads | 11 | 55 / 57 / 4041 | 343 / 5144 | 0.58 | 153 |
| 100 | async | 654 | 969 / 1932 / 2765 | 330 / 4611 | 0.59 | 162 |
| 100 | multi-process | 16 | 55 / 60 / 7481 | 377 / 4420 | 0.59 | 160 |
| 500 | threads | 20 | 55 / 65 / 5889 | 88 / 1568 | 0.68 | 182 |
| 500 | async | 508 | 817 / 1861 / 4698 | 83 / 1546 | 0.69 | 186 |
| 500 | multi-process | 30 | 55 / 75 / 7646 | 76 / 1642 | 0.67 | 181 |
| 1000* | threads | 41 | 55 / 87 / 7988 | 45 / 790 | 0.61 | 169 |
| 1000* | async | 511 | 851 / 1906 / 13 865 | 44 / 791 | 0.62 | 170 |
| 1000* | multi-process | 53 | 57 / 114 / 13 417 | 45 / 792 | 0.62 | 169 |

\* **N = 1000 is from minutes 1–14 of each run** (games ended in that
window, and the means over it); tick lateness is still the whole run. In
the async run the client VM stalled at 14 minutes (below), so the later
part measures the client, not the server. I cut all three modes at the
same point so the rows stay comparable. Over the whole run, threads and
multi-process came out almost the same: 24.0% and 32.1% CPU, 160 and
155 MiB PSS, 4051 and 4026 games.

**The async N = 1000 run.** For 14 minutes it matched the other modes:
about 450 games, client CPU near 52%. Then the client VM's CPU jumped to
100% for about a minute. Nearly every game ended within that minute
(914 games, against about 270 in a normal minute), most likely because bots
that fell behind stopped sending inputs, so their pieces dropped until they
topped out. 216 bots quit with a load-generator error (below). The rest came
back slowly: by minute 20 the client was at 100% CPU again, yet it drove at
most about 140 games for the rest of the run. I don't know what started the stall; the client's other
processes weren't recorded. The server kept up throughout, but its memory
grew from 160 MiB to 980 MiB while it was nearly idle. That is a server
weakness, discussed in section 5.

![Async N = 1000 over time: bots playing, client VM CPU, and server memory](figures/async-1000.png)

**The N = 2000 runs failed on the client.** In all three modes, the first
round of about 950 concurrent games ran, but then 1958–2000 of the 2000
bots quit and the server sat idle from about minute 4. The cause is the
load generator, not the server:

- With the client at 100% CPU, each bot falls behind the server's frames
  and keeps answering each one with an `INPUT`. Several of those arrive
  after the game has ended, and the server correctly answers each late
  `INPUT` with `ERR`.
- The load generator expects at most one such stray `ERR` before the next
  game. When several arrive, it reads one of them as the reply to its next
  `MATCHMAKE` and the bot quits ("expected GAME_START, got Err").
- The 3-minute probes at N = 2000 couldn't catch this, because they only
  played one round.

So the N = 2000 rows of `results/gce/summary.csv` describe the client
breaking, and I left them out of the tables and figures. The probes had
already shown that one client VM can't drive N = 2000.

**Matchmaking** (async, N = 100, 30 minutes; tiers are ticks idled before
each piece; score rate and queue are after the warm-up, Elo is at the end):

| | fun | queue p50 / p95 (ms) | games per bot | draws | mean game (s) | tier 0 / 4 / 10 / 20 score rate | tier 0 / 4 / 10 / 20 mean Elo |
|---|---|---|---|---|---|---|---|
| Elo window | 0.59 | 330 / 4611 | 9.2 | 36% | 162 | 0.80 / 0.58 / 0.37 / 0.20 | 1090 / 1019 / 963 / 928 |
| FIFO | 0.50 | 49 / 3555 | 10.6 | 31% | 139 | 0.86 / 0.62 / 0.35 / 0.13 | 1107 / 1036 / 959 / 899 |

### Local runs (preliminary, macOS)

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

These points come from the GCE runs at N = 10–1000. Where the earlier
local runs pointed elsewhere, I say so.

- **Tick rate.** No mode missed 60 Hz at any N that ran cleanly, so I
  never found the N at which each mode first misses it: it is above 1000
  bots (about 450 games) in all three. The mean interval was 16 666 µs in
  every run, because ticks are scheduled from `t_0` and never drift. The
  worst p99 lateness was 114 µs for multi-process, 87 µs for threads and
  1.9 ms for async; the worst single tick was 13.9 ms late, still inside
  one period.
  - Threads and multi-process tick about 55 µs late at the median at every
    N. Their p99 rises slightly from N = 100 to 1000 (57 → 87 µs and
    60 → 114 µs), the first sign of load. It rises most for multi-process,
    with 450 processes sharing 2 vCPUs.
  - Async is about 1 ms late at every N, even N = 10, so this isn't load.
    Tokio's timer has millisecond granularity: a sleep's deadline rounds up
    to the next millisecond, so a tick fires 0–1 ms late plus the wake-up.
    The 500–675 µs interval spread fits that. This reverses the local
    result, where async looked best: macOS's own 3 ms timer slack hid the
    difference. It doesn't matter at 60 Hz. A game needing sub-millisecond
    ticks would need a finer timer, such as a `timerfd` on its own thread.
- **Memory.** Locally async was lowest and multi-process the clear loser at
  2.4 MiB RSS per child. Measured fairly with PSS on Linux, the three
  modes are nearly equal: 130–151 MiB at about 450 games, or roughly
  300 KiB per game, in every mode. Async is still lowest (130 MiB, against
  146 for threads and 151 for multi-process), since it has no thread stack
  per connection.
  - Multi-process's RSS (1184 MiB) is 8 times its PSS: most of each
    child's pages are the shared binary and libraries. A child costs about
    as much private memory as a game does in the other modes.
  - So the memory is mostly per-game state that every mode has: the game
    session with its two boards, the trace, and the tick-timestamp buffer
    (preallocated for 18 000 ticks, i.e. 288 KB of address space, touched
    as the game goes). I didn't measure how it splits.
  - At about 300 KiB per game, the 3 GB VM has room for several thousand
    games, so memory wasn't close to being the limit here.
- **Slow clients and async memory.** In the async N = 1000 run, once the
  client VM stalled, the server's memory grew from 160 MiB to 980 MiB in
  16 minutes while it was nearly idle. Each async connection's writer task
  drains an unbounded channel. When a client reads slower than 60 frames a
  second, frames pile up in the server without limit. The other modes cap
  this (section 1: a 5 s write timeout in threads, 4 MiB in the
  multi-process parent, a full socket buffer in the game child). Async
  doesn't.
  - Fix: a bounded channel holding a few seconds of frames, dropping the
    peer when it fills, like the other modes.
- **CPU.** At about 450 games the server used 17.6% (async), 23.3%
  (threads) and 28.9% (multi-process) of the VM. So async is cheapest:
  about 25% less than threads and 40% less than multi-process. `pidstat`
  agrees on async against threads (26% against 41% of a vCPU). This
  confirms the local prediction: with 2 tokio workers on 2 vCPUs, the
  park/unpark overhead that made async the most expensive mode on my
  14-core laptop is gone.
  - Threads pays for about 1450 kernel threads waking: each game tick
    wakes the game thread and both players' connection threads.
  - Multi-process pays for switching between 450 address spaces and a
    `fork`/`exec` per game, about 2.4 a second at N = 1000.
  - From about 225 to 450 games, CPU grew 2.2–2.9 times, faster than
    linear, so I wouldn't extrapolate far. Where each mode really runs out
    of CPU is unknown, beyond being above 1000 bots.
- **Bottleneck.** On GCE the bottleneck was the client, not the server. At
  the same load the client VM used about twice the server's CPU (52%
  against 18–29% at N = 1000). Every bot runs its own `LightBot` search per
  piece and handles 60 frames a second, which costs more than the server's
  share of a game. Each server mode needs more or bigger client VMs to be
  pushed to its limit.
  - On the server side, the argument from the local runs still holds. The
    game is 0.14 µs per tick, and the work is the four syscalls per game
    per tick (two reads and two writes) and the wake-ups around them. So a
    mode wins by spending less per wake-up, which is what async does.
  - Further fix: batch one write per tick for all games on a thread
    (`writev`/`io_uring`).
- **Matchmaking.** The 30-minute runs show the benefit that the short local
  runs couldn't. At N = 100, Elo pairing raised fun from 0.50 (FIFO) to
  0.59. It pulled every tier's score rate toward 0.5: the strongest tier
  scored 0.80 against 0.86 under FIFO, and the weakest 0.20 against 0.13.
  - The cost is waiting: median queue time 330 ms against 49 ms, and p95
    4.6 s against 3.6 s.
  - Closer matches also last longer (162 s against 139 s) and end in a
    draw more often (36% against 31%).
  - Ratings still hadn't converged. Each bot played only 9–11 games
    against the roughly 25 needed with K = 32, and the tiers' mean Elo
    spans 928–1090. A 0.80 score rate implies about 240 points above the
    field. Longer runs would widen the gap further.
  - A bigger pool also matches better. Fun rose from 0.43–0.50 at N = 10
    to 0.67–0.69 at N = 500, while p95 queue time fell from 20–30 s, where
    the 30 s window cap decides, to under 1 s at N = 1000. (N = 1000 is
    slightly lower, at 0.61–0.62, because its 14-minute window gives fewer
    games per bot.)
  - The three modes agree to within 0.07 in fun and closely in queue time
    at each N, as they should, since they share the lobby code.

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

- **Do stronger bots always win?** No, but they win most of the time. In
  the 30-minute GCE runs the strongest tier scored 0.80–0.86 at N = 100
  and the weakest 0.13–0.20, depending on the matchmaker (section 4).
  31–39% of games were draws at the 5-minute limit. Locally the figures
  were 0.86–0.90, 0.10 and 21–24% draws, but those short runs couldn't
  record games longer than 150 s.
- **Is Elo a good fit for Tetris?** It is reasonable, since skill is
  roughly one-dimensional and transitive. Its weaknesses:
  - A fixed K = 32 converges slowly from 1000 and stays noisy afterwards.
    Glicko or TrueSkill would track uncertainty and move new bots faster.
  - Draws at the time limit say little about skill, yet count as
    half-wins.
  - Results depend on the seed, which is shared by both players and so
    is fair, but it adds variance that Elo attributes to skill.

## 8. Conclusion

**GCE limits.** On one 2-vCPU server VM, all three modes held 60 Hz at the
largest load one client VM could generate: 1000 bots, about 450 concurrent
games. They used 18–29% of the server's CPU and about 150 MiB. Each mode's
real limit is therefore above 1000 bots and still unknown. Within that
range:

- async used the least CPU and slightly the least memory;
- threads came second on CPU and had the tightest ticks;
- multi-process used the most CPU, and about the same memory as threads
  once shared pages are counted fairly.

**For a million concurrent clients, I would choose async** (or an
equivalent event loop).

- **CPU and connections decide it, not memory per game.** On GCE a game
  cost about the same memory in every mode, about 300 KiB, so 500 000
  games need well over 100 GiB whichever mode runs them. The modes differ
  per connection and per wake-up.
  - Async had the lowest CPU per game: about 25% below threads and 40%
    below multi-process. It holds an idle connection as just a task and a
    socket.
  - Threads would need a million kernel threads, beyond default limits and
    costly to schedule.
  - Multi-process would need half a million processes.
- **Async needs its slow-client hole fixed first.** At that scale some
  clients will always read slowly, and the unbounded outbox (section 5)
  would let them use up the server's memory.
- **Still not one machine.** No paradigm fits a million clients on one VM,
  so the real design is many game servers behind one matchmaking and
  leaderboard service. Inside each game server, async gives the most games
  per CPU. Threads remain a fine choice up to a few thousand connections,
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

The GCE runs in this report were driven by `scripts/experiment.sh all` on
the client VM, which runs the steps above for every mode and N (section 2)
and needs passwordless ssh from the client to the server. It writes
`summary.csv`, `probe.csv` and `limits.txt` on the client and the run
folders on the server. With those copied into `results/gce/`,
`python3 scripts/plots.py` draws `figures/`.
