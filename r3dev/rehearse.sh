#!/bin/sh
# Offline rehearsal of out/r3proii.upt inside the r3dev image (needs qemu-mipsel):
#   docker run --rm -v <project>:/in r3dev sh /in/r3dev/rehearse.sh [stock.zip]
# 1. runs overlay/etc/init.d/S91r3dev under the STOCK MIPS BusyBox with a fake /proc/mounts
# 2. runs the stock recovery updater (rootfs2 /etc/ota_bin/local_ota_update.sh) against the
#    package with fake MTD tools, then checks the kernel/rootfs land byte-identical and the
#    ota partition flips to ota:kernel.
#
# qemu-mipsel -L resolves guest absolute paths sysroot-first, falling back to the host. So
# files that exist in the recovery sysroot (/etc, /tmp) are edited there, while /fake, /pkg and
# /dev/mtdN exist only on the host and are opened as-is. The one device-fs read the scripts
# make, /proc/mtd, is redirected to /fake/mtd (qemu pins /proc to the host's); everything else
# runs unmodified.

HERE=$(cd "$(dirname "$0")" && pwd)
STOCK_ZIP=${1:-/in/HiBy_R3PROII_1.6_202611191824.zip}
STOCK_SHA256=6d82d92518361ebcc82d6df00ca89449b7de8ee6badd2c60a88bb5534f59b00f
OUT=$HERE/out
WORK=/work

fail() { echo "ERROR: $*" >&2; exit 1; }
step() { echo "== $*"; }
md5_of() { md5sum < "$1" | cut -d" " -f1; }

command -v qemu-mipsel >/dev/null 2>&1 || fail "qemu-mipsel not installed (apk add qemu-mipsel)"

step "unpacking the stock recovery rootfs and the built package"
rm -rf "$WORK" /fake
mkdir -p "$WORK/stock" "$WORK/rec"
[ "$(sha256sum < "$STOCK_ZIP" | cut -d" " -f1)" = "$STOCK_SHA256" ] || fail "not the stock HiBy R3 PRO II 1.6 zip"
unzip -q -o "$STOCK_ZIP" '*_burn.zip' -d "$WORK/stock"
unzip -q -o "$WORK"/stock/*_burn.zip 'images/rootfs2.squashfs' 'images/kernel.bin' -d "$WORK/stock/burn"
unsquashfs -processors 4 -d "$WORK/rec" "$WORK/stock/burn/images/rootfs2.squashfs" >/dev/null 2>&1
xorriso -osirrox on -indev "$OUT/r3proii.upt" -extract / /fake/pkg >/dev/null 2>&1

# Device environment at host paths the guest can open directly.
mkdir -p /fake/bin /fake/card/.r3dev
for n in 0 1 2 3 4 5 6; do : > "/dev/mtd$n"; done

# qemu-mipsel -L resolves guest absolute paths sysroot-first with a host fallback. /etc and /tmp
# exist in the recovery sysroot, so the updater scripts are edited there; /fake, /pkg and
# /dev/mtdN exist only on the host and are opened as-is.
sed -i 's|cat /proc/mtd|cat /fake/mtd|' "$WORK/rec"/etc/ota_bin/ota_utils.sh "$WORK/rec"/etc/ota_bin/ota_local_method.sh

# The updater runs on the stock MIPS shell, but qemu hands absolute execve paths to the host.
# A host copy at the same absolute path lets the child writers (simple linear scripts) launch.
cp -a "$WORK/rec/etc/ota_bin" /etc/ota_bin

# --- step 1: the SD-card boot hook under the stock MIPS BusyBox -----------------------------
step "hook: S91r3dev (stock MIPS BusyBox, fake /proc/mounts)"
: > /fake/mounts
printf 'echo hook-ran\n' > /fake/card/.r3dev/init.sh
sed -e 's|/proc/mounts|/fake/mounts|' -e 's|sleep 3|sleep 1|' \
    "$HERE/overlay/etc/init.d/S91r3dev" > /fake/S91r3dev

( qemu-mipsel -L "$WORK/rec" "$WORK/rec/bin/busybox" sh /fake/S91r3dev start ) &
sleep 2
[ -e /fake/card/.r3dev/init.log ] && fail "hook ran with no card mounted"

printf '/dev/mmcblk0p1 /fake/card vfat rw 0 0\n' > /fake/mounts
sleep 2
[ "$(cat /fake/card/.r3dev/init.log 2>/dev/null)" = "hook-ran" ] \
    || fail "hook did not run once the card was mounted: $(cat /fake/card/.r3dev/init.log 2>/dev/null)"
: > /fake/card/.r3dev/init.log
sleep 2
[ -s /fake/card/.r3dev/init.log ] && fail "hook ran twice for the same mount"

: > /fake/mounts
sleep 2
printf '/dev/mmcblk0p1 /fake/card vfat rw 0 0\n' > /fake/mounts
sleep 2
[ "$(cat /fake/card/.r3dev/init.log 2>/dev/null)" = "hook-ran" ] \
    || fail "hook did not re-run after the card was remounted"
echo "   idle without a card, runs once per mount, re-runs after remount"

# --- step 2: the stock recovery updater on the package, fake MTD tools ----------------------
step "updater: local_ota_update.sh (rootfs2) on out/r3proii.upt"

# Fake MTD tools: the scripts need mtdinfo (size line), flash_erase (erase), nandwrite
# (stream -> partition), nanddump (first 256 bytes). They resolve /dev/mtdN to /fake/mtdN.
cat > /fake/bin/nandwrite <<'EOF'
#!/bin/sh
dev=
for a in "$@"; do case "$a" in /dev/*) dev=$a;; esac; done
cat > "/fake/$(basename "$dev")"
EOF
cat > /fake/bin/flash_erase <<'EOF'
#!/bin/sh
dev=
for a in "$@"; do case "$a" in /dev/*) dev=$a;; esac; done
: > "/fake/$(basename "$dev")"
EOF
cat > /fake/bin/nanddump <<'EOF'
#!/bin/sh
dev=
for a in "$@"; do case "$a" in /dev/*) dev=$a;; esac; done
dd if="/fake/$(basename "$dev")" bs=1 count=256 2>/dev/null
EOF
cat > /fake/bin/mtdinfo <<'EOF'
#!/bin/sh
dev=
for a in "$@"; do case "$a" in /dev/*) dev=$a;; esac; done
case "$(basename "$dev")" in
  mtd0) size=524288;   blocks=4;;
  mtd1) size=5242880;  blocks=40;;
  mtd2) size=47185920; blocks=360;;
  mtd3) size=5242880;  blocks=40;;
  mtd4) size=25165824; blocks=192;;
  mtd5) size=524288;   blocks=4;;
  mtd6) size=67108864; blocks=512;;
  *)    size=0;        blocks=0;;
esac
echo "Name:                           $(basename "$dev")"
echo "Type:                           nand"
echo "Eraseblock size:                131072 bytes, 128.0 KiB"
echo "Amount of eraseblocks:          $blocks ($size bytes)"
EOF
chmod 0755 /fake/bin/*

# Partition layout from the burn config; the ota slot starts at kernel2.
cat > /fake/mtd <<'EOF'
dev:    size   erasesize  name
mtd0: 00080000 00020000 "boot"
mtd1: 00500000 00020000 "kernel"
mtd2: 02d00000 00020000 "rootfs"
mtd3: 00500000 00020000 "kernel2"
mtd4: 01800000 00020000 "rootfs2"
mtd5: 00080000 00020000 "ota"
mtd6: 20000000 00020000 "userdata"
EOF
: > /fake/mtd0 /fake/mtd1 /fake/mtd2 /fake/mtd3 /fake/mtd4 /fake/mtd6
printf '%-256s' 'ota:kernel2' > /fake/mtd5

env PATH="/fake/bin:/usr/sbin:/sbin:/usr/bin:/bin" \
    qemu-mipsel -L "$WORK/rec" "$WORK/rec/bin/busybox" sh /etc/ota_bin/local_ota_update.sh /fake/pkg \
    > "$WORK/updater.log" 2>&1
rc=$?
tail -n 20 "$WORK/updater.log"
[ "$rc" = 0 ] || fail "updater exited $rc (see $WORK/updater.log)"

[ "$(md5_of /fake/mtd1)" = "$(md5_of "$WORK/stock/burn/images/kernel.bin")" ] \
    || fail "kernel partition does not match the stock kernel"
[ "$(md5_of /fake/mtd2)" = "$(md5_of "$OUT/rootfs.squashfs")" ] \
    || fail "rootfs partition does not match the built rootfs"
case "$(head -c 12 /fake/mtd5)" in
    ota:kernel*) ;;
    *) fail "ota slot was not flipped to ota:kernel: $(head -c 12 /fake/mtd5)" ;;
esac

step "done"
echo "   hook runs once per mount; updater flashed kernel+rootfs byte-identical and set ota:kernel"
