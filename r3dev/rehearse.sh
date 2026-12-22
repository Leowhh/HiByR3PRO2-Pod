#!/bin/sh
# Offline rehearsal of the RGB666 release against the factory recovery.
# Run in the r3dev image, with the project mounted read-only at /in:
#   docker run --rm --network none -v <project>:/in:ro r3dev sh /in/r3dev/rehearse.sh [stock.zip|recovery.bin]
# qemu-mipsel -L resolves guest absolute paths sysroot-first, falling back to the host. So
# files that exist in the recovery sysroot (/etc, /tmp) are edited there, while /fake, /pkg and
# /dev/mtdN exist only on the host and are opened as-is. The one device-fs read the scripts
# make, /proc/mtd, is redirected to /fake/mtd (qemu pins /proc to the host's); everything else
# runs unmodified.

[ -f /.dockerenv ] && [ ! -e /work ] && [ ! -e /fake ] || exit 99
for n in 0 1 2 3 4 5 6; do [ ! -e "/dev/mtd$n" ] || exit 99; done
HERE=$(cd "$(dirname "$0")" && pwd)
RECOVERY=${1:-/in/HiBy_R3PROII_1.6_202611191824.zip}
STOCK_SHA256=6d82d92518361ebcc82d6df00ca89449b7de8ee6badd2c60a88bb5534f59b00f
RECOVERY_SHA256=6bc14636e5166acb9a321599ad89516759dc14cd62a1187ae5650517dc86a8e1
OUT=$HERE/out/display147/single
WORK=/work

fail() { echo "ERROR: $*" >&2; exit 1; }
step() { echo "== $*"; }
md5_of() { md5sum < "$1" | cut -d" " -f1; }

command -v qemu-mipsel >/dev/null 2>&1 || fail "qemu-mipsel not installed (apk add qemu-mipsel)"

step "unpacking the stock recovery rootfs and the built package"
(cd "$OUT" && sha256sum -c SHA256SUMS) || fail "release checksum mismatch"
unsquashfs -cat "$OUT/rootfs.squashfs" usr/lib/lyra666/r3player.bin | grep -aFq LYRA_R3PROII_XRGB8888_V1 || fail "missing RGB666 player"
mkdir -p "$WORK/stock" || exit 1
case "$(sha256sum < "$RECOVERY" | cut -d' ' -f1)" in
    "$STOCK_SHA256")
        unzip -q "$RECOVERY" '*_burn.zip' -d "$WORK/stock" || exit 1
        unzip -q "$WORK"/stock/*_burn.zip 'images/rootfs2.squashfs' -d "$WORK/stock/burn" || exit 1
        RECOVERY=$WORK/stock/burn/images/rootfs2.squashfs ;;
    "$RECOVERY_SHA256") ;; # Verified, read-only recovery partition dump.
    *) fail "unknown HiBy R3 PRO II 1.6 recovery input" ;;
esac
unsquashfs -processors 4 -d "$WORK/rec" "$RECOVERY" bin sbin lib usr etc tmp >/dev/null || exit 1
xorriso -osirrox on -indev "$OUT/r3proii.upt" -extract / /fake/pkg >/dev/null 2>&1 || exit 1
cat /fake/pkg/ota_v0/xImage.0* > "$WORK/kernel.bin" || exit 1
[ "$(md5_of "$WORK/kernel.bin")" = a4ce11afdb804b3c79e9007c28f4d241 ] || fail "unexpected kernel"

# Device environment at host paths the guest can open directly.
mkdir -p /data /fake/bin
for n in 0 1 2 3 4 5 6; do : > "/dev/mtd$n"; done

# qemu-mipsel -L resolves guest absolute paths sysroot-first with a host fallback. /etc and /tmp
# exist in the recovery sysroot, so the updater scripts are edited there; /fake, /pkg and
# /dev/mtdN exist only on the host and are opened as-is.
sed -i 's|cat /proc/mtd|cat /fake/mtd|' "$WORK/rec"/etc/ota_bin/ota_utils.sh "$WORK/rec"/etc/ota_bin/ota_local_method.sh

# The updater runs on the stock MIPS shell, but qemu hands absolute execve paths to the host.
# A host copy at the same absolute path lets the child writers (simple linear scripts) launch.
cp -a "$WORK/rec/etc/ota_bin" /etc/ota_bin

step "updater: local_ota_update.sh (rootfs2) on the RGB666 release"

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
  mtd6) size=47185920; blocks=360;;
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
mtd0: 00080000 00020000 "uboot"
mtd1: 00500000 00020000 "kernel"
mtd2: 02d00000 00020000 "rootfs"
mtd3: 00500000 00020000 "kernel2"
mtd4: 01800000 00020000 "rootfs2"
mtd5: 00080000 00020000 "ota"
mtd6: 02d00000 00020000 "userdata"
EOF
for n in 0 3 4 6; do echo intact >"/fake/mtd$n"; done
printf '%-256s' 'ota:kernel2' > /fake/mtd5

env PATH="/fake/bin:/usr/sbin:/sbin:/usr/bin:/bin" \
    qemu-mipsel -L "$WORK/rec" "$WORK/rec/bin/busybox" sh /etc/ota_bin/local_ota_update.sh /fake/pkg \
    > "$WORK/updater.log" 2>&1
rc=$?
tail -n 20 "$WORK/updater.log"
[ "$rc" = 0 ] || fail "updater exited $rc (see $WORK/updater.log)"

for n in 0 3 4 6; do echo intact | cmp - "/fake/mtd$n" || fail "unexpected write to mtd$n"; done
cmp /fake/mtd1 "$WORK/kernel.bin" \
    || fail "kernel partition does not match the stock kernel"
cmp /fake/mtd2 "$OUT/rootfs.squashfs" \
    || fail "rootfs partition does not match the built rootfs"
case "$(head -c 12 /fake/mtd5 | tr -d '\000\377 \n')" in
    ota:kernel) ;;
    *) fail "ota slot was not flipped to ota:kernel: $(head -c 12 /fake/mtd5)" ;;
esac

step "done"
echo "   updater flashed kernel+rootfs byte-identical and set ota:kernel"
