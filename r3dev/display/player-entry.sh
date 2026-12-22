#!/bin/sh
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
# S92 invokes this wrapper in the background. Keep USB independent of the
# player's files, including when UBIFS cannot accept a log.
usb_adb_up >/tmp/adbon.log 2>&1
D=/usr/data/r3dev
maintenance() {
    echo "$*" >/tmp/lyra-maintenance
    exit 1
}
BIN=$(/usr/bin/lyra-display player 2>/tmp/lyra-start.log) ||
    maintenance 'check display and player with lyra-display status'
mkdir -p "$D" || maintenance 'userdata unavailable'
/usr/lib/lyra666/supervisor "$BIN" >>/tmp/lyra-start.log 2>&1 ||
    maintenance 'player failed, ADB remains available'
# Normal exit includes the player's graceful SIGTERM shutdown.
sync
reboot
