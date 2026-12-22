# Original HiBy OTA layout, used for the factory self-check and LYRA OS release.
# Caller sets WORK, CHUNK, md5_of and fail.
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

