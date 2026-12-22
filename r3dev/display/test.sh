#!/bin/sh
# Exercise the unpacked launcher with fake sysfs and UBIFS in the build container.
set -eu
[ -f /.dockerenv ] && [ ! -e /dev/mtd0 ] && [ -x /work/result/bin/busybox ] || exit 99
cd /work/result
for file in usr/bin/hiby_player usr/bin/r3player etc/init.d/S91r3dev module_driver/lyra666; do
    [ ! -e "$file" ]
done
! grep -E 'hiby_player$|/r3dev/r3player|display-v1|R3_UXPROBE' usr/bin/hiby_player.sh usr/lib/lyra666/supervisor usr/bin/lyra-display || exit 1
[ "$(grep -c '^    sh lcd_st7701_sbtc033001.sh$' etc/init.d/S22lyra_display)" = 1 ]
! grep -q lcd_st7701 module_driver/driver_default_init_script.sh || exit 1
mkdir -p /fixture/usr/data/r3dev /fixture/proc /fixture/sys/class/graphics/fb0
ln -s /work/result/usr/lib /fixture/usr/lib
cd /fixture
# Exercise the actual S22 order with all hardware actions replaced by a log.
mkdir module_driver tmp
{
    echo 'sh() { echo "$1" >> /fixture/modules; }'
    sed 's@/module_driver@/fixture/module_driver@g;s@/proc/@/fixture/proc/@g;s@/sys/@/fixture/sys/@g;s@/tmp/@/fixture/tmp/@g' /work/result/etc/init.d/S22lyra_display
} > panel
panel() { qemu-mipsel -L /work/result /work/result/bin/busybox sh /fixture/panel start; }
mv sys/class/graphics/fb0 hidden
echo 'Node 0, zone Normal 0 1 0 0 0 0 0 0 0 0 2 0 0' >proc/buddyinfo
panel
[ "$(head -1 modules)" = lcd_st7701_sbtc033001.sh ]
grep -qx soc_efuse.sh modules
rmdir tmp/lyra-panel-init
: > modules
echo 'Node 0, zone Normal 0 1 0 0 0 0 0 0 0 1 0 0 0' >proc/buddyinfo
panel
[ -s tmp/lyra-panel-error ] && ! grep -q lcd_st7701 modules || exit 1
grep -qx soc_efuse.sh modules
mv hidden sys/class/graphics/fb0
echo '/dev/ubi1_0 /usr/data ubifs rw,sync,relatime 0 0' > proc/mounts
fb=sys/class/graphics/fb0
echo 32 > "$fb/bits_per_pixel"
echo 1920 > "$fb/stride"
echo 480,1440 > "$fb/virtual_size"
{
    echo 'df() { echo "/dev/ubi1_0 36696 10000 ${SPACE:-26696} 32% /usr/data"; }'
    sed 's@^DATA=/usr/data@DATA=/fixture/usr/data@;s@/usr/lib/lyra666@/fixture/usr/lib/lyra666@g;s@/proc/@/fixture/proc/@g;s@/sys/@/fixture/sys/@g' /work/result/usr/bin/lyra-display
} > cli
run() { qemu-mipsel -L /work/result /work/result/bin/busybox sh /fixture/cli "$@"; }
reject() { if run "$@" >/dev/null 2>&1; then echo "unexpected success: $*"; exit 1; fi; }
base=/fixture/usr/lib/lyra666/r3player.bin
data=/fixture/usr/data/lyra666
sha=$(sha256sum "$base" | cut -d ' ' -f1)
bytes=$(stat -c %s "$base")
[ "$(run player)" = "$base" ]
echo trial >usr/data/r3dev/display-v1.next
touch usr/data/r3dev/r3player.bin
[ "$(run player)" = "$base" ]
for old in 565 try confirm monitor init; do reject "$old"; done
echo 16 > "$fb/bits_per_pixel"
reject player
echo 32 > "$fb/bits_per_pixel"
echo 960 > "$fb/stride"
reject player
echo 1920 > "$fb/stride"
SPACE=1024 reject prepare "$bytes"
run prepare "$bytes" | grep -qx "ready=$bytes"
head -c 64 "$base" > "$data/r3player.new"
reject install "$sha"
head -c 64 "$base" > "$data/r3player.new"
reject install "$(sha256sum "$data/r3player.new" | cut -d ' ' -f1)"
[ "$(run player)" = "$base" ]
cp "$base" "$data/r3player.new"
run install "$sha" | grep -qx "installed=$sha"
[ "$(run player)" = "$data/r3player.bin" ]
echo interrupted > "$data/r3player.new"
reject install "$sha"
[ "$(run player)" = "$data/r3player.bin" ]
printf '%064d\n' 0 > "$data/$sha.ok"
[ "$(run player)" = "$base" ]
echo bad >> "$data/r3player.bin"
reject player
mv proc/mounts proc/hidden
reject prepare "$bytes"
reject player
echo 'PASS single panel, geometry, legacy isolation, space, build ID, interrupted upload, install and integrity'
