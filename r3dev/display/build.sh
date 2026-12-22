#!/bin/sh
# Offline build in an unprivileged, networkless r3dev container. /release is
# the only output mount. Never bind any real block or MTD devices.
set -eu
[ -f /.dockerenv ] && [ ! -e /dev/mtd0 ] && [ ! -e /work ] || exit 99
HERE=/src/display
WORK=/work
OUT=/release
CHUNK=524288
fail() { echo "$*" >&2; exit 1; }
md5_of() { md5sum < "$1" | cut -d" " -f1; }
. /src/package.sh
mkdir "$WORK"
cd "$WORK"
case "$(od -An -tx1 -N20 /player666 | tr -d '[:space:]')" in
    7f454c46010101??????????????????02000800) ;;
    *) fail 'expected a little-endian MIPS executable' ;;
esac
grep -aFq LYRA_R3PROII_XRGB8888_V1 /player666 || fail 'missing RGB666 build marker'
echo '5efce4c9401f480c62d65e26b6f46d88d770f3d050ce0a7a439494ec99cddfc3  /factory.upt' | sha256sum -c -
xorriso -osirrox on -indev /factory.upt -extract / stockpkg >/tmp/unpack.log 2>&1
cat stockpkg/ota_v0/xImage.0* > kernel.bin
cat stockpkg/ota_v0/rootfs.squashfs.0* > base.img
[ "$(md5_of kernel.bin)" = a4ce11afdb804b3c79e9007c28f4d241 ]
echo '705065554eeee1f84d3da5f66b2f3ae8ff4c474a62bb3110a8b461d872e59a77  base.img' | sha256sum -c -
make_package "$WORK/selftest" "$WORK/kernel.bin" "$WORK/base.img"
diff -r stockpkg selftest
unsquashfs -processors 4 -no-progress -d root base.img > /tmp/base.log
cd root
sha256sum -c - <<'SUMS'
5e4e62bba38827186071d5b7a73316ecf8703a6032ab1f83d246f9caa7988db9  module_driver/lcd_st7701_sbtc033001.ko
cd05377992353a1eec905ead9d1598adb01e86a64e78b026abbad36c4c69e3f1  module_driver/soc_fb.ko
9fb94fac41fb0797cb173e1af7ce0552b3ced439e0daa2b258d35a3e1267dd41  module_driver/driver_default_init_script.sh
1ed03a80239032c6d363e8bdc9b6485dacac086e2bfe61403866a7c40fd25857  usr/bin/hiby_player.sh
8d65ac2ddce232b2934047be493a2dd394da83faca2c048594754e27d8b61f41  usr/resource/set_functions.json
33d022a0653290d4e64789f770977912a86cc05c46949d5de1eb9df858ebb9fd  /src/player-supervisor.sh
SUMS
# The pinned ELF has lcdc_data at .data+0 (file offset 0x13d0).
# The RGB666 panel takes XRGB8888 input (fb_fmt=2, little-endian u32 at +44).
cd module_driver
ko=lcd_st7701_sbtc033001.ko
printf '\002' | dd of="$ko" bs=1 seek=5116 conv=notrunc 2>/dev/null
echo "ddcfaffddd5ba8357ae08dbff43f189dc6f943981acd718be6c0e069507b386a  $ko" | sha256sum -c -
# Keep the proven S21/S22 order and 1 MiB HGL reservation. Even without a
# contiguous framebuffer, continue bring-up of the USB and efuse drivers.
init=driver_default_init_script.sh
{
    cat <<'PANEL'
#!/bin/sh
[ "$1" = start ] || exit 0
cd /module_driver || exit 1
if [ ! -e /sys/class/graphics/fb0 ] && mkdir /tmp/lyra-panel-init &&
    awk '$4=="Normal" {for (i=15;i<=NF;i++) n+=$i} END {exit !(n>0)}' /proc/buddyinfo; then
    sh lcd_st7701_sbtc033001.sh
else
    echo 'LCD registration skipped' >/tmp/lyra-panel-error
fi
PANEL
    sed '1,/^sh lcd_st7701_sbtc033001.sh$/d' "$init"
} > ../etc/init.d/S22lyra_display
sed -i '/^sh lcd_st7701_sbtc033001.sh$/,$d' "$init"
sed -i 's/sahd_hgl_mem_size=6291456/sahd_hgl_mem_size=1048576/' sa_hgl_dma.sh
grep -q 'sahd_hgl_mem_size=1048576' sa_hgl_dma.sh
cd ..
# Keep the verified USB menu setting and replace the factory UI in this tree only.
sed -i 's/"usb_mode":0/"usb_mode":1/' usr/resource/set_functions.json
echo '468b6d65e97e21f2cc4a0f41be5748fbba2f6c7191249adb90c95bb958cb1b45  usr/resource/set_functions.json' | sha256sum -c -
rm usr/bin/hiby_player
echo 'LYRA OS r147 / HiBy R3 PRO II 1.6 / RGB666 / ADB v1' > etc/r3dev-release
mkdir usr/lib/lyra666
cp /player666 usr/lib/lyra666/r3player.bin
sha256sum /player666 | cut -d ' ' -f1 > usr/lib/lyra666/base.sha256
# Reuse the heartbeat/suspend handling, without the development frame recorder.
sed -e '2,/^set -u$/{ /^set -u$/!d; }' -e 's@^BIN=.*@BIN=${1:?missing validated player}@' \
    -e '/^export R3_UX/d' -e '/^# 沿用/d' -e '/^    # 正常退出/d' \
    /src/player-supervisor.sh > usr/lib/lyra666/supervisor
cp "$HERE/lyra-display" usr/bin/lyra-display
cp "$HERE/player-entry.sh" usr/bin/hiby_player.sh
chmod 0755 usr/lib/lyra666/r3player.bin usr/lib/lyra666/supervisor \
    usr/bin/hiby_player.sh usr/bin/lyra-display etc/init.d/S22lyra_display
for script in usr/bin/hiby_player.sh usr/lib/lyra666/supervisor usr/bin/lyra-display etc/init.d/S22lyra_display module_driver/driver_default_init_script.sh; do
    [ -x "$script" ] && sh -n "$script" || fail "$script"
done
sed -n '/^usb_adb_up() {$/,/^}$/p' usr/bin/hiby_player.sh > "$WORK/usb-adb.sh"
echo "26679cb116f379b87f0bf788cab9ff6961c452c5e43612aa3d471b577a38c6fb  $WORK/usb-adb.sh" | sha256sum -c -
grep -q '^BIN=\${1:' usr/lib/lyra666/supervisor
cd "$WORK"
mksquashfs root "$OUT/rootfs.squashfs" -comp lzo -b 131072 -processors 4 -noappend > /tmp/mk.log
size=$(stat -c %s "$OUT/rootfs.squashfs")
echo "rootfs bytes $size / 47185920"
[ "$size" -le 47185920 ] || fail 'rootfs too large'
make_package "$WORK/pkg" "$WORK/kernel.bin" "$OUT/rootfs.squashfs"
xorriso -as mkisofs -quiet -r -J -V CDROM -o "$OUT/r3proii.upt" "$WORK/pkg"
xorriso -osirrox on -indev "$OUT/r3proii.upt" -extract / check >/tmp/verify.log 2>&1
diff -r pkg check
check_chain xImage check/ota_v0
check_chain rootfs.squashfs check/ota_v0
cat check/ota_v0/xImage.0* | cmp - kernel.bin
cat check/ota_v0/rootfs.squashfs.0* | cmp - "$OUT/rootfs.squashfs"
unsquashfs -no-progress -d result "$OUT/rootfs.squashfs" > /tmp/result.log
cmp root/module_driver/lcd_st7701_sbtc033001.ko result/module_driver/lcd_st7701_sbtc033001.ko
for f in module_driver/lcd_st7701_sbtc033001.sh module_driver/soc_fb.ko sbin/usb_adb_enable.sh usr/bin/adbd etc/init.d/adb/S440adb etc/init.d/S21mount_ubifs usr/bin/bootmode.sh; do
    unsquashfs -cat base.img "$f" | cmp - "result/$f"
done
cmp /player666 result/usr/lib/lyra666/r3player.bin
for f in usr/lib/lyra666/r3player.bin usr/bin/hiby_player.sh usr/bin/lyra-display usr/lib/lyra666/supervisor etc/init.d/S22lyra_display module_driver/driver_default_init_script.sh; do
    test -x "result/$f"
done
sh "$HERE/test.sh"
cd "$OUT"
sha256sum r3proii.upt rootfs.squashfs > SHA256SUMS
cat SHA256SUMS
