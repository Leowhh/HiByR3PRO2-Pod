#!/bin/sh
# QA 专用：扫描进行到一半时强杀播放器，验证中断后的进程重启恢复。
LOG=/usr/data/r3dev/qa-player-qa-scan-kill.log
MARK=/usr/data/r3dev/qa-watch-kill.log
i=0
while [ $i -lt 90 ]; do
    if [ -f "$LOG" ] && grep -q scanning "$LOG" && ! grep -q 'scan done' "$LOG"; then
        for p in $(ps | awk '$NF ~ /r3player$/ {print $1}'); do
            kill -9 "$p"
        done
        echo "KILLED_DURING_SCAN i=$i" >> "$MARK"
        exit 0
    fi
    i=$((i + 1))
    sleep 1
done
echo "WATCH_TIMEOUT" >> "$MARK"
