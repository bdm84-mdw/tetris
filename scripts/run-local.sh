#!/usr/bin/env bash
# run-local.sh <mode> <bots> <seconds> [rest] [extra server flags...]
# Server, sampler and load generator on this machine; results in
# results/<mode>-<bots>[-fifo]/. On GCE run the same three pieces on two VMs.
set -eu
mode=$1 bots=$2 secs=$3 rest=${4:-20}
shift $(( $# < 4 ? $# : 4 ))
dir=results/$mode-$bots$( [[ " $* " == *" --fifo "* ]] && echo -fifo || true )
rm -rf "$dir" && mkdir -p "$dir/traces" "$dir/ticks"
ulimit -n 65536 2>/dev/null || ulimit -n 10240
bin=target/release
"$bin/tetris-server" --resources resources --port 0 --mode "$mode" --trace-dir "$dir/traces" \
  --tick-stats "$dir/ticks" --leaderboard "$dir/leaderboard.txt" "$@" 2> "$dir/server.log" &
server=$!
until grep -q "listening on" "$dir/server.log"; do sleep 0.1; done
port=$(grep -o '[0-9]*$' "$dir/server.log" | head -1)
scripts/measure.sh "$dir/measure.csv" 5 &
sampler=$!
"$bin/load-generator" --server "127.0.0.1:$port" --resources resources --bots "$bots" \
  --duration "$secs" --rest "$rest" --out "$dir/loadgen" 2> "$dir/loadgen.log" || true
kill "$sampler" "$server"
wait 2>/dev/null || true
python3 scripts/analyze.py "$dir"
