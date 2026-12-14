#!/bin/sh
# 单行 soak 快照，供宿主定期 adb shell 调用；只读。
up=$(cut -d' ' -f1 /proc/uptime)
p=$(ps | awk '$NF ~ /r3player$/ {print $1; exit}')
avail=$(awk '/MemAvailable/{print $2}' /proc/meminfo)
if [ -z "$p" ]; then
  echo "$up,0,0,0,$avail,0,,,0,"
  exit 0
fi
vals=$(awk '/VmRSS/{r=$2} /VmData/{d=$2} /Threads/{t=$2} END{print r","d","t}' /proc/$p/status 2>/dev/null)
cur=$(awk -F= '/^cur=/{print $2; exit}' /usr/data/r3dev/state.txt 2>/dev/null)
pos=$(awk -F= '/^pos=/{print $2; exit}' /usr/data/r3dev/state.txt 2>/dev/null)
bytes=$(wc -c < /usr/data/r3dev/state.txt 2>/dev/null)
pcm=$(awk '/^state:/{print $2; exit}' /proc/asound/card0/pcm0p/sub0/status 2>/dev/null)
echo "$up,$vals,$avail,1,$cur,$pos,$bytes,$pcm"
