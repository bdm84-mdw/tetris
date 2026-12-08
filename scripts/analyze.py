#!/usr/bin/env python3
"""analyze.py <run-dir> [--warmup S] [--max-files N]

Summarises one run as a CSV row (prints the header too with --header):
tick interval and lateness (µs), queue times (ms), fun, how many bots were
active, server memory (MiB) and CPU. Tick files are sampled (--max-files)
because long runs write millions of lines.

fun = 1 - 2 * mean over bots of |score rate - 0.5|, where a bot's score
rate is (wins + draws/2) / games after the warmup. 1 means every bot wins
half its games; 0 means every game was one-sided."""
import csv, os, random, statistics, sys
from collections import defaultdict

FIELDS = ["run", "games", "concurrent_games", "active_pct", "interval_mean_us",
          "interval_sd_us", "late_p50_us", "late_p99_us", "late_max_us",
          "queue_p50_ms", "queue_p95_ms", "queue_p99_ms", "fun", "mean_game_s",
          "pss_mib", "rss_mib", "threads", "procs", "cpu_pct"]

def pct(xs, p):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(p / 100 * len(xs)))] if xs else ""

def ticks(d, max_files):
    files = [f for f in os.listdir(d) if not f.startswith(".")]
    random.seed(0)
    files = random.sample(files, min(max_files, len(files)))
    iv, late = [], []
    for f in files:
        for line in open(os.path.join(d, f)):
            _, i, l = line.split()
            iv.append(int(i)); late.append(int(l))
    return iv, late

def main():
    args = sys.argv[1:]
    run = args[0]
    warmup = float(args[args.index("--warmup") + 1]) if "--warmup" in args else 60
    max_files = int(args[args.index("--max-files") + 1]) if "--max-files" in args else 3000
    row = {"run": os.path.basename(run.rstrip("/"))}

    iv, late = ticks(os.path.join(run, "ticks"), max_files)
    if iv:
        row.update(interval_mean_us=round(statistics.mean(iv)), interval_sd_us=round(statistics.pstdev(iv)),
                   late_p50_us=pct(late, 50), late_p99_us=pct(late, 99), late_max_us=max(late))

    games = list(csv.DictReader(open(os.path.join(run, "loadgen", "games.csv"))))
    later = [g for g in games if float(g["at_s"]) >= warmup] or games
    queue = [int(g["queue_ms"]) for g in later]
    score = defaultdict(list)
    for g in later:
        score[g["bot"]].append({"WIN": 1, "DRAW": 0.5, "LOSS": 0}[g["outcome"]])
    rates = [statistics.mean(s) for s in score.values()]
    row.update(games=len(games) // 2, queue_p50_ms=pct(queue, 50), queue_p95_ms=pct(queue, 95),
               queue_p99_ms=pct(queue, 99),
               fun=round(1 - 2 * statistics.mean(abs(r - 0.5) for r in rates), 3) if rates else "",
               mean_game_s=round(statistics.mean(int(g["game_ms"]) for g in later) / 1000, 1) if later else "")

    act = [r for r in csv.DictReader(open(os.path.join(run, "loadgen", "activity.csv")))
           if float(r["t_s"]) >= warmup]
    if act:
        row["concurrent_games"] = round(statistics.mean(int(r["playing"]) for r in act) / 2)
        row["active_pct"] = round(100 * statistics.mean(
            (int(r["queued"]) + int(r["playing"])) / max(1, int(r["connected"])) for r in act))

    m = [r for r in csv.DictReader(open(os.path.join(run, "measure.csv"))) if float(r["t_s"]) >= warmup]
    def mean(key, scale=1):
        vals = [float(r[key]) for r in m if r[key]]
        return round(statistics.mean(vals) / scale, 1) if vals else ""
    row.update(pss_mib=mean("pss_kib", 1024), rss_mib=mean("rss_kib", 1024), threads=mean("threads"),
               procs=mean("procs"), cpu_pct=mean("cpu_pct"))

    out = csv.DictWriter(sys.stdout, FIELDS)
    if "--header" in args:
        out.writeheader()
    out.writerow(row)

main()
