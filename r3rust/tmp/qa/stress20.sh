#!/bin/sh
# Same-process 20-round navigation stress. BusyBox sleep is integer-only.
E=/usr/data/r3dev/qa-evinj
LOG=/usr/data/r3dev/qa-touch-events.log
MEM=/tmp/qa-stress20-r94.csv
: > "$LOG"
echo "round,uptime_s,rss_kb,hwm_kb,vmdata_kb,threads" > "$MEM"
inj() { "$E" "$@" >> "$LOG" 2>&1; }
inj 240 620 240 250 280 14 40
sleep 3
inj 152 414 152 414 60 1 60
sleep 10
p=$(pidof r3player)
r=1
while [ $r -le 20 ]; do
  inj 240 540 240 240 240 12 30
  sleep 1
  inj 240 240 240 540 240 12 30
  sleep 1
  if [ $((r % 2)) -eq 0 ]; then
    inj 196 171 196 171 60 1 50
    sleep 1
    inj 76 171 76 171 60 1 50
    sleep 1
  fi
  inj 52 80 52 80 60 1 50
  sleep 1
  inj 152 414 152 414 60 1 50
  sleep 1
  rss=$(awk '/VmRSS/{print $2}' /proc/$p/status)
  hwm=$(awk '/VmHWM/{print $2}' /proc/$p/status)
  data=$(awk '/VmData/{print $2}' /proc/$p/status)
  thr=$(awk '/Threads/{print $2}' /proc/$p/status)
  echo "$r,$(cut -d' ' -f1 /proc/uptime),$rss,$hwm,$data,$thr" >> "$MEM"
  echo "ROUND_DONE=$r" >> "$LOG"
  r=$((r + 1))
done
echo STRESS_DONE >> "$LOG"
