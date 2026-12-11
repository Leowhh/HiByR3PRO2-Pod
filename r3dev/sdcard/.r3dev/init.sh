#!/bin/sh
# Runs as root on the player each time the SD card holding this folder is mounted.
# Everything printed here ends up in .r3dev/init.log next to this script.

# Dev mode: stop the stock UI when a "no_ui" file sits next to this script.
# Kill the wrapper first, otherwise it reboots the device when the player exits.
# The custom boot wrapper (which runs our own player) sets custom-boot and must
# not be killed here.
if [ -e "$(dirname "$0")/no_ui" ] && [ ! -e /usr/data/r3dev/custom-boot ]; then
    killall hiby_player.sh 2>/dev/null
    killall hiby_player 2>/dev/null
    echo "r3dev: stock UI stopped (no_ui)"
fi

echo "r3dev hook ran at $(date)"
echo "--- release ---";    cat /etc/r3dev-release
echo "--- uname ---";      uname -a
echo "--- cmdline ---";    cat /proc/cmdline
echo "--- memory ---";     head -4 /proc/meminfo
echo "--- cpu ---";        cat /proc/cpuinfo
echo "--- mtd ---";        cat /proc/mtd
echo "--- partitions ---"; cat /proc/partitions
echo "--- mounts ---";     cat /proc/mounts
echo "--- modules ---";    lsmod
echo "--- sound ---";      cat /proc/asound/cards /proc/asound/pcm; amixer
echo "--- display ---";    fbset; cat /sys/class/graphics/fb0/virtual_size
echo "--- input ---";      cat /proc/bus/input/devices
echo "--- power ---";      ls /sys/class/power_supply
for p in /sys/class/power_supply/*; do
    echo "$p: $(cat $p/type $p/status $p/capacity $p/online 2>/dev/null | tr '\n' ' ')"
done
echo "--- backlight ---";  cat /sys/class/backlight/*/max_brightness /sys/class/backlight/*/brightness
echo "--- leds ---";       ls /sys/class/leds
echo "--- network ---";    ls /sys/class/net; ip addr
echo "--- usb gadget ---"; ls /sys/kernel/config/usb_gadget
echo "--- processes ---";  ps
echo "--- user data ---";  ls -la /data
echo "--- dmesg tail ---"; dmesg | tail -60

# Rust smoke test: drop a "rust_run" file next to this script and the built
# binaries (hello, r3player) at the card root.
D="$(dirname "$0")"
if [ -e "$D/rust_run" ]; then
    echo "--- rust hello ---"
    "$D/../hello"
    echo "hello rc=$?"
    echo "--- rust player (10s) ---"
    "$D/../r3player" &
    rp=$!
    sleep 10
    kill $rp 2>/dev/null
    wait $rp 2>/dev/null
    echo "player stopped"
fi

# To switch the USB port to ADB, put an empty file named "enable_adb" next to this script.
[ -e "$(dirname "$0")/enable_adb" ] && /usr/bin/adbon

exit 0
