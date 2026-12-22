#!/bin/sh
# Host entry. The original HiBy 1.6 UPT and the RGB666 player are read-only.
set -eu
cd "$(dirname "$0")/.."
out=$PWD/out/display147/single
mkdir -p "$out"
stage=$(mktemp -d "$out/.build.XXXXXX")
docker run --rm --network none --security-opt=no-new-privileges \
    --mount "type=bind,src=$PWD/display,dst=/src/display,readonly" \
    --mount "type=bind,src=$PWD/player-supervisor.sh,dst=/src/player-supervisor.sh,readonly" \
    --mount "type=bind,src=$PWD/package.sh,dst=/src/package.sh,readonly" \
    --mount "type=bind,src=$PWD/../firmware/HiBy_R3PROII_1.6/outer/r3proii.upt,dst=/factory.upt,readonly" \
    --mount "type=bind,src=$PWD/../r3rust/out/rgb666/r3player666,dst=/player666,readonly" \
    --mount "type=bind,src=$stage,dst=/release" \
    "${R3DEV_IMAGE:-r3dev}" sh /src/display/build.sh
# Do not replace the last verified package with a failed test build.
mv -f "$stage/rootfs.squashfs" "$stage/r3proii.upt" "$stage/SHA256SUMS" "$out/"
rmdir "$stage"
