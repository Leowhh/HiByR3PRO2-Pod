#!/bin/sh
# One-shot device test: tear the adb gadget down completely, then bring it
# back with the exact logic of the custom boot wrapper (usb_adb_up).
D=/usr/data/r3dev
exec >>"$D/usbtest.log" 2>&1
echo "=== usbtest $(date)"
/etc/init.d/adb/S440adb stop
sleep 2
echo "--- after stop: configfs ---"
ls /sys/kernel/config 2>&1
echo "--- after stop: udc ---"
ls /sys/class/udc 2>&1
echo "--- wrapper logic ---"
if [ -d /sys/kernel/config/usb_gadget/adb_demo ]; then
    echo "adb_demo already present"
    exit 0
fi
if [ -d /sys/kernel/config/usb_gadget/android0 ]; then
    /usr/bin/usb_dev_mass_storage.sh stop /dev/mmcblk0p1
fi
if [ -d /sys/kernel/config/usb_gadget ] &&
   [ -z "$(ls -A /sys/kernel/config/usb_gadget 2>/dev/null)" ]; then
    umount /sys/kernel/config
fi
/etc/init.d/adb/S440adb start
sleep 3
echo "--- after start: gadgets ---"
ls /sys/kernel/config/usb_gadget 2>&1
echo "--- after start: udc ---"
ls /sys/class/udc 2>&1
echo "--- adb_demo UDC ---"
cat /sys/kernel/config/usb_gadget/adb_demo/UDC 2>&1
echo "--- processes ---"
ps | grep -E 'adbd|adbserver' | grep -v grep
echo "=== done"
