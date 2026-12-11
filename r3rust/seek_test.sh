#!/bin/sh
# 无界面 seek 自测：$1 = 音频文件，$2 = 跳转秒数，$3 = 运行秒数，$4 = PCM 设备（可选）
F="$1"
S="$2"
SECS="$3"
DEV="$4"
if [ -z "$DEV" ]; then DEV=hw:0,0; fi
R3_AUDIO_DEV="$DEV" R3_AUDIO_ONLY=1 R3_SEEK_TEST="$S" /usr/data/r3dev/r3player "$F" > /tmp/seek.log 2>&1 &
PID=$!
sleep "$SECS"
kill -9 "$PID" 2>/dev/null
wait "$PID" 2>/dev/null
cat /tmp/seek.log
