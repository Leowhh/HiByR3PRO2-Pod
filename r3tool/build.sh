#!/bin/sh
# Builds r3tool/out/hello for the R3 PRO II with the musl soft-float toolchain.
# Runs inside the r3tool image with the project mounted at /in:
#   docker run --rm -v <project>:/in r3tool sh /in/r3tool/build.sh

set -e

OUT=/in/r3tool/out
mkdir -p "$OUT"

mipsel-linux-muslsf-gcc \
    -march=mips32r2 -mabi=32 -msoft-float \
    -Os -static -no-pie \
    -o "$OUT/hello" /in/r3tool/hello.c -lm

mipsel-linux-muslsf-gcc \
    -march=mips32r2 -mabi=32 -msoft-float \
    -Os -static -no-pie \
    -o "$OUT/fbprobe" /in/r3tool/fbprobe.c

echo "built $OUT/hello: $(stat -c %s "$OUT/hello") bytes"
echo "built $OUT/fbprobe: $(stat -c %s "$OUT/fbprobe") bytes"
file "$OUT/hello" "$OUT/fbprobe"
