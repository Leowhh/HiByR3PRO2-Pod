#!/bin/sh
# Temporary S91 hook: run the USB gadget teardown/rebuild test once, then
# behave like the normal hook (enable_adb -> adbon).
D=/usr/data/r3dev
mkdir -p "$D"
echo "usbtest hook $(date)" >> "$D/hook.log"
if [ ! -e "$D/usbtest.ran" ]; then
    touch "$D/usbtest.ran"
    sh "$D/usbtest.sh"
fi
[ -e "$(dirname "$0")/enable_adb" ] && /usr/bin/adbon
exit 0
