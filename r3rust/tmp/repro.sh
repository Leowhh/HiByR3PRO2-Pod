#!/bin/sh
# 完整复现：点歌 -> 暂停 -> 拖进度 -> 回桌面 -> 进设置 -> 返回桌面
for p in $(ps | awk '$NF ~ /hiby_player.sh/ {print $1}'); do kill -9 $p; done
killall -9 r3player 2>/dev/null
sleep 1
(setsid /usr/bin/hiby_player > /usr/data/r3dev/pre.log 2>&1 &)
sleep 12
killall -9 hiby_player 2>/dev/null
sleep 2
R3_SCRIPT="drag:240,600,240,300@600;tap:135,412@2500;tap:240,430@4200;tap:240,660@5200;drag:150,589,330,589@6500;drag:240,200,240,660@8000;tap:56,88@9500;tap:325,568@11000;tap:60,95@13500" \
  setsid /usr/data/r3dev/r3player >> /usr/data/r3dev/player.log 2>&1 &
sleep 16
ps | grep r3player | grep -v grep
