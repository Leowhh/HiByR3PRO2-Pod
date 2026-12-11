#!/bin/sh
# 用 pre.sh 的启动路径带 R3_SCRIPT 起播放器，驱动到某个面板后抓一帧。
# $1 = 模式行按钮 x（240 列表 / 318 歌词 / 396 信息）
X="${1:-240}"
cp /usr/data/r3dev/pre.sh /usr/data/r3dev/pre.sh.cur 2>/dev/null
sed -e "s#(setsid /usr/data/r3dev/r3player#(R3_SCRIPT=\"drag:240,600,240,300@1500;tap:240,430@4000;tap:$X,434@9000\" setsid /usr/data/r3dev/r3player#" \
    /usr/data/r3dev/pre.sh.cur > /usr/data/r3dev/pre.sh
sh /usr/data/r3dev/pre.sh > /tmp/pre_out.log 2>&1
cp /usr/data/r3dev/pre.sh.cur /usr/data/r3dev/pre.sh
sleep 14
dd if=/dev/fb0 of=/tmp/panel.raw bs=691200 count=1 2>/dev/null
ls -l /tmp/panel.raw
grep -E "script:" /usr/data/r3dev/player.log | tail -5
