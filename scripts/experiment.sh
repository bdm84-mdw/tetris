#!/usr/bin/env bash
# experiment.sh probe | measure | all | run MODE N [SECS] [REST] [SERVER FLAGS...]
#
# The Part 5 experiment. Run it on the client VM from the repo folder, under
# nohup so it keeps going after you log out:
#   nohup scripts/experiment.sh all >> experiment.log 2>&1 </dev/null &
# The load generator runs here. The server runs on $SERVER over ssh (default
# 10.0.0.3, the tetris-server VM, with this repo in ~/$REMOTE_DIR), so this
# machine needs a passwordless ssh key for it. SERVER=local runs everything on
# this machine, for trying the script out.
#
#   probe    per mode, 3-min runs with no rest at N = 500, 1000, 2000, ...
#            until the server falls behind; upper bound = 2 x the last good N
#   measure  30-min runs at N = 10, 100, 500, 1000, 2000, 5000, 7500, 10000,
#            ... (and each mode's bound), every mode at one N before the next N,
#            so a run cut short still compares all modes; async N=100 with
#            --fifo comes right after the N=100 round
#   all      probe, then measure
#   run      a single run, e.g. `run threads 100 120`
#
# probe, measure and all can be restarted after a stop: runs already in
# probe.csv or summary.csv, and modes already in limits.txt, are skipped. The
# run that was going when it stopped is redone.
#
# Results are kept on the SERVER VM, in ~/$REMOTE_DIR/results/gce/: one folder
# per run, summary.csv (measure), probe.csv and limits.txt (probe). After each
# run, the client's files are copied there, analyze.py summarises the run, and
# the run's tick files are deleted (KEEP_TICKS=1 keeps them). During a run only
# every k-th game's tick file is kept (k = N/500, about 5000 files per 30-min
# run), so long runs at high N can't fill the disk. analyze.py samples 3000.
set -u
cd "$(dirname "$0")/.."
SERVER=${SERVER:-10.0.0.3}
REMOTE_DIR=${REMOTE_DIR:-tetris}
MODES=${MODES:-threads async multi-process}
OUT=${OUT:-results/gce}
PORT=${PORT:-7878}
PROBE_SECS=${PROBE_SECS:-180}
SECS=${SECS:-1800}
REST=${REST:-20}
MAX_N=${MAX_N:-16000}       # the client VM has ~28k ports, and a run's ports linger
KEEP_TICKS=${KEEP_TICKS:-0}
PERIOD_US=16667
NS=${NS:-10 100 500 1000 2000 5000 7500 10000 15000 20000}
ADDR=${SERVER#*@}
[ "$SERVER" = local ] && ADDR=127.0.0.1
SSH_OPTS="-o BatchMode=yes -o StrictHostKeyChecking=accept-new"
FILES='ulimit -n 1048576 2>/dev/null || ulimit -n 65536 2>/dev/null || ulimit -n 10240'

log() { echo "$(date '+%F %T') $*" >&2; }

on_server() {
  if [ "$SERVER" = local ]; then bash -c "$1"
  else ssh -n $SSH_OPTS "$SERVER" "cd $REMOTE_DIR && $1"; fi
}

# col NAME OUT: column NAME of a header + row
col() { printf '%s\n' "$2" | awk -F, -v k="$1" 'NR==1{for(i=1;i<=NF;i++) if($i==k) c=i} NR==2 && c{print $c}'; }

# record FILE OUT: append the row, writing the header first if FILE is new
record() {
  [ -n "$2" ] || return 0
  [ -s "$1" ] || printf '%s\n' "$2" | head -1 > "$1"
  printf '%s\n' "$2" | sed -n 2p >> "$1"
}

# saved FILE NAME: the header + row of run NAME if FILE has it, else nothing
saved() { [ -s "$1" ] && awk -F, -v n="$2" 'NR==1{h=$0} NR>1 && $1==n{print h; print; exit}' "$1"; }

# measured NAME MODE N SECS REST [SERVER FLAGS]: one summary.csv run, unless done
measured() {
  if [ -n "$(saved "$OUT/summary.csv" "$1")" ]; then log "$1: already in summary.csv; skipped"; return; fi
  record "$OUT/summary.csv" "$(run_one "$@")"
  sleep 10
}

# run_one NAME MODE N SECS REST [SERVER FLAGS]: prints a header + row
run_one() {
  local name=$1 mode=$2 n=$3 secs=$4 rest=$5
  shift 5
  local dir=$OUT/$name flags="$*" sampler="" k=$(( n / 500 ))
  [ $k -ge 1 ] || k=1
  log "$name: $mode, N=$n, ${secs}s, rest ${rest}s $flags"
  # Background jobs get their own line: `a && b &` would keep ssh open.
  on_server "[ -f $OUT/.pids ] && kill \$(cat $OUT/.pids) 2>/dev/null
    pkill -x tetris-server; sleep 1
    rm -rf $dir; mkdir -p $dir/ticks; : > $OUT/.pids
    $FILES
    nohup target/release/tetris-server --resources resources --port $PORT --mode $mode \
      --tick-stats $dir/ticks --leaderboard $dir/leaderboard.txt $flags </dev/null >/dev/null 2>$dir/server.log &
    echo \$! >> $OUT/.pids
    nohup scripts/measure.sh $dir/measure.csv 5 </dev/null >/dev/null 2>&1 &
    echo \$! >> $OUT/.pids
    if command -v pidstat >/dev/null; then
      nohup pidstat -h -u -r -C tetris-server 5 </dev/null >$dir/pidstat.txt 2>&1 &
      echo \$! >> $OUT/.pids
    fi
    if [ $k -gt 1 ]; then
      nohup scripts/experiment.sh prune $dir/ticks $k </dev/null >/dev/null 2>&1 &
      echo \$! >> $OUT/.pids
    fi
    for i in \$(seq 50); do grep -q 'listening on' $dir/server.log && exit 0; sleep 0.2; done
    cat $dir/server.log; exit 1" >&2 || { log "$name: server did not start"; return 1; }

  if [ "$SERVER" != local ]; then
    rm -rf "$dir" && mkdir -p "$dir"
    scripts/measure.sh "$dir/client.csv" 5 & # this machine's CPU, to spot a saturated client
    sampler=$!
  fi
  (eval "$FILES"; exec target/release/load-generator --server "$ADDR:$PORT" --resources resources \
    --bots "$n" --duration "$secs" --rest "$rest" --out "$dir/loadgen" 2>"$dir/loadgen.log")
  [ -n "$sampler" ] && kill "$sampler"
  on_server "kill \$(cat $OUT/.pids) 2>/dev/null; pkill -x tetris-server; rm -f $OUT/.pids; true"

  if [ "$SERVER" != local ]; then
    scp -q -r $SSH_OPTS "$dir/loadgen" "$dir/loadgen.log" "$dir/client.csv" "$SERVER:$REMOTE_DIR/$dir/" ||
      log "$name: copying client files to the server failed"
  fi
  local out failed cpu
  out=$(on_server "python3 scripts/analyze.py $dir --header") || { log "$name: analyze failed"; return 1; }
  [ "$KEEP_TICKS" = 1 ] || on_server "rm -rf $dir/ticks; [ -f $dir/pidstat.txt ] && gzip -f $dir/pidstat.txt; true"
  failed=$(grep -c '^bot ' "$dir/loadgen.log")
  cpu=""
  [ -f "$dir/client.csv" ] &&
    cpu=$(awk -F, 'NR>1 && $1>=60 {s+=$6; n++} END{if(n) printf "%.1f", s/n}' "$dir/client.csv")
  out=$(printf '%s\n' "$out" | awk -v f="$failed" -v c="$cpu" \
    'NR==1{print $0 ",failed_bots,client_cpu_pct"} NR==2{print $0 "," f "," c}')
  log "$name: $(printf '%s\n' "$out" | sed -n 2p)"
  printf '%s\n' "$out"
}

# keeping up: games were played, p99 tick lateness within one period, at most
# 1% of bots failed, and the client itself not saturated
healthy() {
  local n=$1 p99 games failed cpu
  p99=$(col late_p99_us "$2") games=$(col games "$2") failed=$(col failed_bots "$2") cpu=$(col client_cpu_pct "$2")
  [ -n "$p99" ] && [ "${games:-0}" -gt 0 ] && [ "$p99" -le $PERIOD_US ] && [ $((${failed:-0} * 100)) -le "$n" ] ||
    return 1
  if [ -n "$cpu" ] && awk -v c="$cpu" 'BEGIN{exit !(c > 90)}'; then
    log "client CPU at $cpu%: the client, not the server, is the limit here"
    return 1
  fi
}

limit_of() { [ -f "$OUT/limits.txt" ] && awk -v m="$1" '$1==m{print $2}' "$OUT/limits.txt"; }

probe() {
  for mode in $MODES; do
    if [ -n "$(limit_of "$mode")" ]; then log "$mode: already probed (limits.txt); skipped"; continue; fi
    local n=500 good=0 out
    while [ $n -le "$MAX_N" ]; do
      out=$(saved "$OUT/probe.csv" "probe-$mode-$n")
      if [ -n "$out" ]; then
        log "probe-$mode-$n: already in probe.csv; skipped"
      else
        out=$(run_one "probe-$mode-$n" "$mode" "$n" "$PROBE_SECS" 0)
        record "$OUT/probe.csv" "$out"
        sleep 10
      fi
      healthy "$n" "$out" || break
      good=$n n=$((n * 2))
    done
    local limit=$((2 * good))
    [ $limit -ge 500 ] || limit=500
    [ $limit -le "$MAX_N" ] || limit=$MAX_N
    log "$mode: kept up at N=$good; upper bound $limit"
    echo "$mode $limit" >> "$OUT/limits.txt"
    sleep 10
  done
}

measure() {
  [ -s "$OUT/limits.txt" ] || { log "no $OUT/limits.txt: run probe first"; exit 1; }
  local mode limit limits=""
  for mode in $MODES; do
    limit=$(limit_of "$mode")
    [ -n "$limit" ] || log "$mode: no upper bound in limits.txt; skipped"
    limits="$limits $limit"
  done
  # each N for every mode, then the next N; a mode runs NS up to its own bound,
  # plus the bound itself
  for n in $(printf '%s\n' $NS $limits | sort -nu); do
    for mode in $MODES; do
      limit=$(limit_of "$mode")
      [ -n "$limit" ] && [ "$n" -le "$limit" ] || continue
      case " $NS $limit " in *" $n "*) ;; *) continue ;; esac
      measured "$mode-$n" "$mode" "$n" "$SECS" "$REST"
    done
    if [ "$n" = 100 ] && [ -n "$(limit_of async)" ]; then
      case " $MODES " in *" async "*) measured async-100-fifo async 100 "$SECS" "$REST" --fifo ;; esac
    fi
  done
}

case ${1:-} in
  prune) # prune DIR K (used on the server): keep only every K-th game's tick file
    while sleep 20; do
      [ -d "$2" ] || exit 0
      find "$2" -name '*.txt' | awk -F'[-.]' -v k="$3" '$(NF-1) % k' | xargs rm -f
    done ;;
  probe) mkdir -p "$OUT"; probe ;;
  measure) mkdir -p "$OUT"; measure ;;
  all) mkdir -p "$OUT"; probe && measure ;;
  run)
    [ $# -ge 3 ] || { sed -n '/^set -u/q;2,$p' "$0"; exit 2; }
    mkdir -p "$OUT"
    name=$2-$3
    case " $* " in *" --fifo "*) name=$name-fifo ;; esac
    run_one "$name" "$2" "$3" "${4:-$SECS}" "${5:-$REST}" "${@:6}" ;;
  *) sed -n '/^set -u/q;2,$p' "$0"; exit 2 ;;
esac
log "done"
