#!/bin/sh
# 轻量内存采样：只读 /proc，不写 /usr/data，避免干扰渲染与闪存。
pid=$1
out=$2
interval=${3:-0.25}
echo "uptime_s,rss_kb,rss_anon_kb,vmdata_kb,vmstk_kb,threads,memavail_kb" > "$out"
while [ -d "/proc/$pid" ]; do
  up=$(cut -d' ' -f1 /proc/uptime)
  vals=$(awk '/VmRSS/{rss=$2} /RssAnon/{anon=$2} /VmData/{data=$2} /VmStk/{stk=$2} /Threads/{thr=$2} END{print rss "," anon "," data "," stk "," thr}' "/proc/$pid/status" 2>/dev/null)
  avail=$(awk '/MemAvailable/{print $2}' /proc/meminfo)
  echo "$up,$vals,$avail" >> "$out"
  if [ "$interval" = "0.25" ] && command -v usleep >/dev/null 2>&1; then
    usleep 250000
  else
    case "$interval" in *.*) sleep 1 ;; *) sleep "$interval" ;; esac
  fi
done
echo "gone,$(cut -d' ' -f1 /proc/uptime),,,,," >> "$out"
