#!/bin/sh
# Custom boot path for the HiBy R3 PRO II.
# Same contract as the stock wrapper (S92_03 runs this, reboot when it
# returns), but it starts our player instead of the stock UI.
#
# The player itself mounts the TF card (stock did that through sys_server),
# so the .r3dev card hook keeps working without the stock UI. ADB is brought
# up here so a bad build still leaves a remote way in; if the player dies
# within 15 s we fall back to the stock UI for the rest of the session.

D=/usr/data/r3dev
mkdir -p "$D"
touch "$D/custom-boot"

killall    hiby_player &>/dev/null
killall -9 hiby_player &>/dev/null

# adb_demo gadget + adbd. This is the recovery channel now that the stock
# UI's USB menu is gone. S440adb refuses to run while configfs is mounted, so
# clear an empty mount or a leftover storage gadget first; adbd itself binds
# the UDC through /sbin/usb_adb_enable.sh.
usb_adb_up() {
    [ -d /sys/kernel/config/usb_gadget/adb_demo ] && return 0
    if [ -d /sys/kernel/config/usb_gadget/android0 ]; then
        /usr/bin/usb_dev_mass_storage.sh stop /dev/mmcblk0p1 >/dev/null 2>&1
    fi
    if [ -d /sys/kernel/config/usb_gadget ] &&
       [ -z "$(ls -A /sys/kernel/config/usb_gadget 2>/dev/null)" ]; then
        umount /sys/kernel/config 2>/dev/null
    fi
    /etc/init.d/adb/S440adb start
}
usb_adb_up >"$D/adbon.log" 2>&1

PLAYER=$D/r3player
[ -x "$PLAYER" ] || PLAYER=/usr/bin/r3player

if [ ! -x "$PLAYER" ]; then
    echo "no r3player available, starting stock UI" >>"$D/player.log"
    /usr/bin/hiby_player
else
    "$PLAYER" >>"$D/player.log" 2>&1 &
    pid=$!
    sleep 15
    if kill -0 "$pid" 2>/dev/null; then
        wait "$pid"
        echo "player exited rc=$?" >>"$D/player.log"
    else
        wait "$pid"
        echo "player died early rc=$?, starting stock UI" >>"$D/player.log"
        /usr/bin/hiby_player
    fi
fi

sleep 1
reboot
