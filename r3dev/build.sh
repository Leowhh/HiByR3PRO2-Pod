#!/bin/sh
# Build out/r3proii.upt from the stock HiBy R3 PRO II 1.6 zip plus overlay/.
# Runs inside the r3dev image with the project folder mounted at /in:
#   docker run --rm -v <project>:/in r3dev sh /in/r3dev/build.sh [stock.zip]

STOCK_ZIP=${1:-/in/HiBy_R3PROII_1.6_202611191824.zip}
STOCK_SHA256=6d82d92518361ebcc82d6df00ca89449b7de8ee6badd2c60a88bb5534f59b00f
ROOTFS_PARTITION=47185920
CHUNK=524288

HERE=$(cd "$(dirname "$0")" && pwd)
OUT=$HERE/out
WORK=/work

fail() { echo "ERROR: $*" >&2; exit 1; }
step() { echo "== $*"; }
md5_of() { md5sum < "$1" | cut -d" " -f1; }

step "unpacking $STOCK_ZIP"
[ "$(sha256sum < "$STOCK_ZIP" | cut -d" " -f1)" = "$STOCK_SHA256" ] || fail "not the stock HiBy R3 PRO II 1.6 zip"
rm -rf "$WORK"
mkdir -p "$WORK/stockpkg"
unzip -q "$STOCK_ZIP" -d "$WORK/stock"
unzip -q "$WORK/stock"/*_burn.zip -d "$WORK/stock/burn"
xorriso -osirrox on -indev "$WORK/stock/r3proii.upt" -extract / "$WORK/stockpkg" >/dev/null 2>&1
IMAGES=$WORK/stock/burn/images

step "unpacking the stock rootfs"
unsquashfs -processors 4 -d "$WORK/rootfs" "$IMAGES/rootfs.squashfs" > "$WORK/unsquashfs.log" 2>&1

step "applying overlay/"
(cd "$HERE/overlay" && find . -type f) > "$WORK/overlay.list"
while read -r f; do
    dst=$WORK/rootfs/${f#./}
    mkdir -p "$(dirname "$dst")"
    cp "$HERE/overlay/$f" "$dst"
    case "$f" in
        *.so)
            chmod 0644 "$dst"
            echo "   added ${f#./} (binary)"
            continue
            ;;
        */usr/bin/r3player|*/usr/bin/hiby_player)
            chmod 0755 "$dst"
            echo "   added ${f#./} (binary)"
            continue
            ;;
    esac
    tr -d '\r' < "$dst" > "$dst.lf" && mv "$dst.lf" "$dst"
    [ "$(tr -d '\000' < "$dst" | wc -c)" -eq "$(wc -c < "$dst")" ] || fail "$f contains NUL bytes"
    case "$dst" in
        */etc/init.d/*|*/usr/bin/*) chmod 0755 "$dst" ;;
        *) chmod 0644 "$dst" ;;
    esac
    echo "   added ${f#./}"
done < "$WORK/overlay.list"

step "enabling the USB device mode menu"
SET_FUNCTIONS=$WORK/rootfs/usr/resource/set_functions.json
grep -q '"usb_mode":0' "$SET_FUNCTIONS" || fail 'set_functions.json has no "usb_mode":0'
sed -i 's/"usb_mode":0/"usb_mode":1/' "$SET_FUNCTIONS"

cat > "$WORK/rootfs/etc/r3dev-release" <<EOF
r3dev build $(date -u +%Y-%m-%dT%H:%M:%SZ) on HiBy R3 PRO II 1.6 (202611191824)
etc/init.d/S91r3dev runs .r3dev/init.sh from the SD card as root
usr/resource/set_functions.json has usb_mode set to 1 (USB device mode menu)
EOF
chmod 0644 "$WORK/rootfs/etc/r3dev-release"

step "packing rootfs.squashfs"
mkdir -p "$OUT"
mksquashfs "$WORK/rootfs" "$OUT/rootfs.squashfs" -comp lzo -b 131072 -noappend -processors 4 > "$WORK/mksquashfs.log" 2>&1
rootfs_size=$(stat -c %s "$OUT/rootfs.squashfs")
[ "$rootfs_size" -le "$ROOTFS_PARTITION" ] || fail "rootfs.squashfs is $rootfs_size bytes; the partition holds $ROOTFS_PARTITION"

# Splits an image into the stock chunk chain: <name>.NNNN.<md5 of the previous chunk, the whole
# image for the first one>, one md5 per chunk in ota_md5_<name>.<image md5>, and a block in
# ota_update.in.
stage_image() {
    type=$1; name=$2; file=$3; dir=$4
    size=$(stat -c %s "$file")
    md5=$(md5_of "$file")
    prev=$md5
    : > "$dir/ota_md5_$name.$md5"
    i=0
    while [ $((i * CHUNK)) -lt "$size" ]; do
        chunk=$dir/$name.$(printf %04d "$i")
        dd if="$file" of="$chunk" bs=$CHUNK skip="$i" count=1 2>/dev/null
        chunk_md5=$(md5_of "$chunk")
        mv "$chunk" "$chunk.$prev"
        echo "$chunk_md5" >> "$dir/ota_md5_$name.$md5"
        prev=$chunk_md5
        i=$((i + 1))
    done
    printf 'img_type=%s\nimg_name=%s\nimg_size=%s\nimg_md5=%s\n\n' "$type" "$name" "$size" "$md5" >> "$dir/ota_update.in"
}

make_package() {
    pkg=$1; kernel=$2; rootfs=$3
    mkdir -p "$pkg/ota_v0"
    cp "$WORK/stockpkg/recovery" "$WORK/stockpkg/boot_guard_ota.sh" "$WORK/stockpkg/ota_config.in" "$pkg/"
    cp "$WORK/stockpkg/ota_v0/ota_v0.ok" "$pkg/ota_v0/"
    printf 'ota_version=0\n\n' > "$pkg/ota_v0/ota_update.in"
    stage_image kernel xImage "$kernel" "$pkg/ota_v0"
    stage_image rootfs rootfs.squashfs "$rootfs" "$pkg/ota_v0"
}

step "checking that the layout reproduces the stock .upt"
make_package "$WORK/selftest" "$IMAGES/kernel.bin" "$IMAGES/rootfs.squashfs"
diff -r "$WORK/stockpkg" "$WORK/selftest" > "$WORK/selftest.diff" || { cat "$WORK/selftest.diff"; fail "package layout differs from the stock .upt"; }

step "building r3proii.upt"
make_package "$WORK/pkg" "$IMAGES/kernel.bin" "$OUT/rootfs.squashfs"
xorriso -as mkisofs -quiet -r -J -V CDROM -o "$OUT/r3proii.upt" "$WORK/pkg" 2>/dev/null

step "verifying r3proii.upt"
rm -rf "$WORK/check"
mkdir -p "$WORK/check"
xorriso -osirrox on -indev "$OUT/r3proii.upt" -extract / "$WORK/check" >/dev/null 2>&1

check_chain() {
    name=$1; dir=$2
    list=$(ls "$dir"/ota_md5_$name.*)
    prev=${list#*ota_md5_$name.}
    i=0
    while [ -e "$dir/$name.$(printf %04d "$i").$prev" ]; do
        chunk=$dir/$name.$(printf %04d "$i").$prev
        want=$(sed -n "$((i + 1))p" "$list")
        [ "$(md5_of "$chunk")" = "$want" ] || fail "$name chunk $i fails its md5"
        prev=$want
        i=$((i + 1))
    done
    [ "$i" = "$(wc -l < "$list")" ] || fail "$name: $i chunks for $(wc -l < "$list") md5s"
    echo "   $name: $i chunks, md5 chain intact"
}

check_chain xImage "$WORK/check/ota_v0"
check_chain rootfs.squashfs "$WORK/check/ota_v0"
cat "$WORK"/check/ota_v0/rootfs.squashfs.0* > "$WORK/reassembled"
[ "$(md5_of "$WORK/reassembled")" = "$(md5_of "$OUT/rootfs.squashfs")" ] || fail "rootfs does not survive the .upt round trip"
cat "$WORK"/check/ota_v0/xImage.0* > "$WORK/reassembled"
[ "$(md5_of "$WORK/reassembled")" = "$(md5_of "$IMAGES/kernel.bin")" ] || fail "kernel does not survive the .upt round trip"
echo "   reassembled rootfs and kernel match the built images"

upt_md5=$(md5_of "$OUT/r3proii.upt")
printf '%s  output/r3proii/images/r3proii.upt\n' "$upt_md5" > "$OUT/r3proii_md5.txt"
cat > "$OUT/build-info.txt" <<EOF
stock zip sha256   $STOCK_SHA256
kernel             stock, unchanged, $(md5_of "$IMAGES/kernel.bin")
rootfs.squashfs    $(md5_of "$OUT/rootfs.squashfs")  $rootfs_size of $ROOTFS_PARTITION bytes
r3proii.upt        $upt_md5  $(stat -c %s "$OUT/r3proii.upt") bytes
changes            $(sed -n '2,$p' "$WORK/rootfs/etc/r3dev-release" | tr '\n' ';')
EOF

step "done"
cat "$OUT/build-info.txt"
