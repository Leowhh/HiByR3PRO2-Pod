#!/bin/sh
# Builds the custom frontend for the R3 PRO II (static musl + static alsa-lib).
#   docker run --rm -v <project>:/in r3tool sh /in/r3player/build.sh

set -e

OUT=/in/r3player/out
mkdir -p "$OUT"

mipsel-linux-muslsf-gcc \
    -march=mips32r2 -mabi=32 -msoft-float \
    -Os -static -no-pie -ffunction-sections -fdata-sections \
    -I/opt/alsa/include \
    -o "$OUT/r3player" /in/r3player/main.c \
    -L/opt/alsa/lib -lasound -lpthread -lm -Wl,--gc-sections

echo "built $OUT/r3player: $(stat -c %s "$OUT/r3player") bytes"
file "$OUT/r3player"
