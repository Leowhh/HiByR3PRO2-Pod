#!/bin/sh
# Push the Rust binaries to a running R3 PRO II over ADB and smoke-test them.
# Usage: ./deploy.sh [audio file already on the device]
#   e.g. ./deploy.sh "/usr/data/mnt/sd_0/MUSIC/xxx.flac"
# RUN_SECS controls how long the player stays up (default 8).
set -e
cd "$(dirname "$0")"

# This pcsuite 41 client is the one that can open the device's ADB interface.
ADB="${ADB:-C:/Program Files (x86)/pcsuite/adb_41/adb.exe}"
D=/usr/data/r3dev
RUN_SECS="${RUN_SECS:-8}"

MSYS_NO_PATHCONV=1 "$ADB" wait-for-device
MSYS_NO_PATHCONV=1 "$ADB" shell "mkdir -p $D"
MSYS_NO_PATHCONV=1 "$ADB" push out/hello out/r3player "$D/"
MSYS_NO_PATHCONV=1 "$ADB" shell "chmod +x $D/hello $D/r3player; echo 85 > /sys/class/backlight/backlight_pwm0/brightness; $D/hello"

# Stop the stock UI (wrapper first, otherwise it reboots the device when the
# player exits), then show the Rust frontend and dump its log.
TRACK="$1"
MSYS_NO_PATHCONV=1 "$ADB" shell "killall hiby_player.sh 2>/dev/null; killall hiby_player 2>/dev/null; $D/r3player \"$TRACK\" > $D/player.log 2>&1 & sleep $RUN_SECS; cat $D/player.log; killall r3player 2>/dev/null"
