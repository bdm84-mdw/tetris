#!/usr/bin/env bash
# measure.sh <out.csv> [seconds]
# Every few seconds: how many tetris-server processes and threads exist, their
# summed RSS and PSS (KiB), and machine-wide CPU busy %. PSS splits shared
# pages between processes, so it is the fair total for multi-process mode.
# Linux reads /proc; elsewhere only RSS and summed %CPU (from ps) are filled.
out=$1
every=${2:-5}
echo "t_s,procs,threads,rss_kib,pss_kib,cpu_pct" > "$out"
start=$(date +%s)
cpu_times() { awk '/^cpu /{print $2+$3+$4+$7+$8, $2+$3+$4+$5+$6+$7+$8}' /proc/stat; }
[ -r /proc/stat ] && read -r busy0 total0 < <(cpu_times)
while sleep "$every"; do
  pids=$(pgrep -x tetris-server)
  procs=$(echo "$pids" | grep -c .)
  if [ -r /proc/stat ]; then
    threads=0 rss=0 pss=0
    for pid in $pids; do
      t=$(awk '/^Threads:/{print $2}' /proc/$pid/status 2>/dev/null) || continue
      r=$(awk '/^VmRSS:/{print $2}' /proc/$pid/status 2>/dev/null)
      p=$(awk '/^Pss:/{print $2}' /proc/$pid/smaps_rollup 2>/dev/null)
      threads=$((threads + ${t:-0})) rss=$((rss + ${r:-0})) pss=$((pss + ${p:-0}))
    done
    read -r busy total < <(cpu_times)
    cpu=$(awk -v b=$((busy - busy0)) -v t=$((total - total0)) 'BEGIN{printf "%.1f", t ? 100*b/t : 0}')
    busy0=$busy total0=$total
  else
    threads= pss=
    read -r rss cpu < <(ps -o rss=,%cpu= -p "$(echo $pids | tr ' ' ,)" 2>/dev/null | awk '{r+=$1; c+=$2} END{print r+0, c+0}')
  fi
  echo "$(( $(date +%s) - start )),$procs,$threads,$rss,$pss,$cpu" >> "$out"
done
