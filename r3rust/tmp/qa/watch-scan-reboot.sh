#!/bin/sh
# QA 专用：发现指定轮次进入扫描且尚未完成时，立即重启设备。
LOG=/usr/data/r3dev/qa-player-qa-reboot-scan5.log
MARK=/usr/data/r3dev/qa-watch-scan.log
i=0
while [ $i -lt 90 ]; do
    if [ -f "$LOG" ] && grep -q scanning "$LOG" && ! grep -q 'scan done' "$LOG"; then
        echo "REBOOT_DURING_SCAN i=$i" >> "$MARK"
        sync
        reboot
        exit 0
    fi
    i=$((i + 1))
    sleep 1
done
echo "WATCH_TIMEOUT" >> "$MARK"
