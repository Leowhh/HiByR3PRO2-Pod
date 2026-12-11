#!/bin/sh
# 带 UI 脚本的启动：用法 sh run.sh "drag:240,620,240,250@800;tap:152,414@2600"
for p in $(ps | awk '$NF ~ /hiby_player.sh/ {print $1}'); do kill -9 $p; done
killall -9 r3player 2>/dev/null
sleep 1
echo "=== stock ui warmup ==="
(setsid /usr/bin/hiby_player > /usr/data/r3dev/pre.log 2>&1 &)
sleep 12
killall -9 hiby_player 2>/dev/null
sleep 2
echo "=== start player ==="
R3_SCRIPT="$1" setsid /usr/data/r3dev/r3player >> /usr/data/r3dev/player.log 2>&1 &
sleep 6
ps | grep r3player | grep -v grep
