#!/bin/sh
# One-shot on-device audio test with stock-matching mixer + PCM params.
WPID=$(ps | awk '$NF=="/usr/bin/hiby_player.sh"{print $1}')
echo "wrapper pid: $WPID"
[ -n "$WPID" ] && kill -9 $WPID
sleep 1
killall -9 r3player 2>/dev/null
PP=$(ps | awk '$NF=="/usr/bin/hiby_player"{print $1}')
echo "player pid: $PP"
[ -n "$PP" ] && kill -9 $PP
sleep 1
ps | grep hiby_player | grep -v grep
echo "--- mixer ---"
amixer -c 0 cset numid=8 3
amixer -c 0 cset numid=1 104
amixer -c 0 cset numid=2 104
amixer -c 0 cset numid=9 0
echo "--- start ---"
TRACK="/data/mnt/sd_0/MUSIC/邓紫棋/2009-18/G.E.M.邓紫棋-A.I.N.Y..flac"
if [ ! -f "$TRACK" ]; then
    TRACK=$(find /data/mnt/sd_0/MUSIC -name '*.flac' 2>/dev/null | head -n 1)
fi
echo "track: $TRACK"
uptime
chmod 755 /usr/data/r3dev/r3player
R3_AUDIO_ONLY=1 /usr/data/r3dev/r3player "$TRACK" > /usr/data/r3dev/audio10.log 2>&1 &
echo "child: $!"
sleep 12
uptime
tail -40 /usr/data/r3dev/audio10.log
