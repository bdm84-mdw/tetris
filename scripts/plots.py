#!/usr/bin/env python3
"""plots.py [results-dir]: draws the GCE figures for REPORT.md into figures/
(at the repo root, since results/ is gitignored and left out of the package).

scaling.png  server CPU, memory (PSS), p99 tick lateness and p95 queue time
             against N, one line per mode, for the healthy runs (N <= 1000).
async-1000.png  the async N=1000 run over time: bots playing and server memory.

The N=2000 runs are left out: the client VM failed in them (see REPORT.md).
At N=1000, CPU, memory and queue time use only 60-840 s in every mode, because
the client VM stalled at 14 minutes in the async run; tick lateness is the
whole run (only the sampled tick files' summary survives)."""
import csv, os, statistics, sys

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt

R = sys.argv[1] if len(sys.argv) > 1 else "results/gce"
OUT = "figures"
NS = [10, 100, 500, 1000]
MODES = ["threads", "async", "multi-process"]
# Reference categorical slots 1-3 (blue, orange, aqua); marker shape is the
# second channel, so identity never rests on color alone.
COLOR = {"threads": "#257de0", "async": "#f47230", "multi-process": "#00b894"}
MARKER = {"threads": "o", "async": "s", "multi-process": "^"}
TEXT, TEXT2, GRID = "#191919", "#666666", "#e6e6e6"
STALL = 840  # s: when the client VM stalled in async-1000


def rows():
    return {r["run"]: r for r in csv.DictReader(open(os.path.join(R, "summary.csv")))}


def window(run, lo, hi):
    """CPU, PSS and p95 queue time of `run` restricted to [lo, hi) seconds."""
    m = [r for r in csv.DictReader(open(os.path.join(R, run, "measure.csv"))) if lo <= float(r["t_s"]) < hi]
    g = [r for r in csv.DictReader(open(os.path.join(R, run, "loadgen", "games.csv"))) if lo <= float(r["at_s"]) < hi]
    q = sorted(int(r["queue_ms"]) for r in g)
    return {"cpu_pct": statistics.mean(float(r["cpu_pct"]) for r in m),
            "pss_mib": statistics.mean(float(r["pss_kib"]) for r in m) / 1024,
            "queue_p95_ms": q[int(0.95 * len(q))]}


def style(ax, title, ylabel):
    ax.set_title(title, loc="left", fontsize=11, color=TEXT, pad=8)
    ax.set_ylabel(ylabel, color=TEXT2, fontsize=9)
    ax.set_xscale("log")
    ax.set_xticks(NS, [str(n) for n in NS])
    ax.minorticks_off()
    ax.set_xlabel("bots (N)", color=TEXT2, fontsize=9)
    ax.grid(True, color=GRID, linewidth=0.8)
    ax.set_axisbelow(True)
    for s in ("top", "right"):
        ax.spines[s].set_visible(False)
    for s in ("left", "bottom"):
        ax.spines[s].set_color("#bbbbbb")
    ax.tick_params(colors=TEXT2, labelsize=8)


def label_ends(ax, ends, gap=0.07):
    """Names each line at its right end, nudged apart so no two labels overlap."""
    ax.figure.canvas.draw()  # fix the limits so data -> axes fractions is final
    to_axes = ax.transData + ax.transAxes.inverted()
    pos = sorted((to_axes.transform((NS[-1], y))[1], m) for m, y in ends.items())
    placed = []
    for y, m in pos:
        if placed and y - placed[-1][0] < gap:
            y = placed[-1][0] + gap
        placed.append((y, m))
    shift = max(0, placed[-1][0] - 0.97)  # keep the top label inside the panel
    x = to_axes.transform((NS[-1], 1))[0]
    for y, m in placed:
        ax.annotate(m, (x, y - shift), xycoords="axes fraction", xytext=(10, 0), textcoords="offset points",
                    va="center", fontsize=8, color=TEXT)


def scaling():
    data = rows()
    fixed = {m: window(f"{m}-1000", 60, STALL) for m in MODES}
    panels = [("cpu_pct", "Server CPU", "% of the 2-vCPU VM", False),
              ("pss_mib", "Server memory (PSS)", "MiB", False),
              ("late_p99_us", "p99 tick lateness", "µs (log)", True),
              ("queue_p95_ms", "p95 queue time", "ms (log)", True)]
    fig, axes = plt.subplots(2, 2, figsize=(10, 7.2))
    for ax, (key, title, ylabel, logy) in zip(axes.flat, panels):
        style(ax, title, ylabel)
        if logy:
            ax.set_yscale("log")
        ends = {}
        for mode in MODES:
            ys = []
            for n in NS:
                v = float(data[f"{mode}-{n}"][key])
                if n == 1000 and key in fixed[mode]:
                    v = fixed[mode][key]
                ys.append(v)
            ax.plot(NS, ys, color=COLOR[mode], linewidth=2, marker=MARKER[mode], markersize=7,
                    markeredgecolor="white", markeredgewidth=1.5, label=mode)
            ends[mode] = ys[-1]
        ax.set_xlim(7, 3000)
        if key == "late_p99_us":
            ax.axhline(16667, color="#999999", linewidth=1, linestyle=(0, (4, 3)))
            ax.annotate("one tick (16,667 µs)", (8, 16667), xytext=(0, -12), textcoords="offset points",
                        fontsize=8, color=TEXT2)
            ax.set_ylim(30, 40000)
        label_ends(ax, ends)
    handles, labels = axes.flat[0].get_legend_handles_labels()
    fig.legend(handles, labels, loc="upper center", ncol=3, frameon=False, fontsize=9,
               bbox_to_anchor=(0.5, 1.0))
    fig.text(0.01, 0.005, "GCE, c4d-highcpu-2 server and client, 30-minute runs. N = 2000 omitted (client failed). "
             "N = 1000: CPU, memory and queue time from minutes 1-14 (client stalled later in the async run).",
             fontsize=7.5, color=TEXT2)
    fig.tight_layout(rect=(0, 0.02, 1, 0.96))
    fig.savefig(os.path.join(OUT, "scaling.png"), dpi=150)


def async_timeline():
    act = list(csv.DictReader(open(os.path.join(R, "async-1000", "loadgen", "activity.csv"))))
    m = list(csv.DictReader(open(os.path.join(R, "async-1000", "measure.csv"))))
    c = list(csv.DictReader(open(os.path.join(R, "async-1000", "client.csv"))))
    fig, axes = plt.subplots(3, 1, figsize=(9, 7), sharex=True)
    series = [
        (axes[0], [float(r["t_s"]) / 60 for r in act], [int(r["playing"]) for r in act], "Bots playing", "bots"),
        (axes[1], [float(r["t_s"]) / 60 for r in c], [float(r["cpu_pct"]) for r in c], "Client VM CPU", "%"),
        (axes[2], [float(r["t_s"]) / 60 for r in m], [float(r["pss_kib"]) / 1024 for r in m],
         "Async server memory (PSS)", "MiB"),
    ]
    for ax, x, y, title, ylabel in series:
        ax.plot(x, y, color=COLOR["async"], linewidth=2)
        ax.axvline(STALL / 60, color="#999999", linewidth=1, linestyle=(0, (4, 3)))
        ax.set_title(title, loc="left", fontsize=11, color=TEXT, pad=6)
        ax.set_ylabel(ylabel, color=TEXT2, fontsize=9)
        ax.set_ylim(bottom=0)
        ax.grid(True, color=GRID, linewidth=0.8)
        ax.set_axisbelow(True)
        for s in ("top", "right"):
            ax.spines[s].set_visible(False)
        ax.tick_params(colors=TEXT2, labelsize=8)
    axes[0].annotate("client VM stalls (14 min)", (STALL / 60, 1), xycoords=("data", "axes fraction"),
                     xytext=(6, -10), textcoords="offset points", fontsize=8, color=TEXT2)
    axes[2].set_xlabel("minutes into the run", color=TEXT2, fontsize=9)
    fig.tight_layout()
    fig.savefig(os.path.join(OUT, "async-1000.png"), dpi=150)


os.makedirs(OUT, exist_ok=True)
scaling()
async_timeline()
print("wrote", os.path.join(OUT, "scaling.png"), "and", os.path.join(OUT, "async-1000.png"))
