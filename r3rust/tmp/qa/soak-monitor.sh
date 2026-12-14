#!/bin/sh
# 独立 soak 监视：只读 proc/state，采样写 tmpfs，避免两小时写 flash。
tag=${1:-c7}
seconds=${2:-7000}
dir=/usr/data/r3dev
mem=/tmp/qa-soak-$tag-memory.csv
prog=/tmp/qa-soak-$tag-progress.csv
echo "uptime_s,rss_kb,vmdata_kb,threads,memavail_kb" > "$mem"
echo "wall_utc,uptime_s,alive,cur,pos,state_bytes,pcm_state" > "$prog"
end=$(( $(cut -d' ' -f1 /proc/uptime | cut -d. -f1) + seconds ))
while [ "$(cut -d' ' -f1 /proc/uptime | cut -d. -f1)" -lt "$end" ]; do
  p=$(ps | awk '$NF ~ /r3player$/ {print $1; exit}')
  up=$(cut -d' ' -f1 /proc/uptime)
  if [ -n "$p" ]; then
    vals=$(awk '/VmRSS/{rss=$2} /VmData/{data=$2} /Threads/{thr=$2} END{print rss "," data "," thr}' /proc/$p/status 2>/dev/null)
    avail=$(awk '/MemAvailable/{print $2}' /proc/meminfo)
    echo "$up,$vals,$avail" >> "$mem"
    cur=$(awk -F= '/^cur=/{print $2; exit}' $dir/state.txt 2>/dev/null)
    pos=$(awk -F= '/^pos=/{print $2; exit}' $dir/state.txt 2>/dev/null)
    bytes=$(wc -c < $dir/state.txt 2>/dev/null)
    pcm=$(awk '/^state:/{print $2; exit}' /proc/asound/card0/pcm0p/sub0/status 2>/dev/null)
    echo "$(date -u +%Y-%m-%dT%H:%M:%SZ),$up,1,$cur,$pos,$bytes,$pcm" >> "$prog"
  else
    avail=$(awk '/MemAvailable/{print $2}' /proc/meminfo)
    echo "$up,0,0,0,$avail" >> "$mem"
    echo "$(date -u +%Y-%m-%dT%H:%M:%SZ),$up,0,,,0," >> "$prog"
  fi
  sleep 10
done
echo "done $(date -u +%Y-%m-%dT%H:%M:%SZ) uptime=$(cut -d' ' -f1 /proc/uptime)" > /tmp/qa-soak-$tag.done
