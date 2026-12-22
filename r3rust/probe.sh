#!/bin/sh
# Device-side, read-only capture. Build tmp/qa/fb_read.c for MIPS first.
set -eu
reader=${R3_QA_FB_READ:-/usr/data/r3dev/fb-read}
[ -x "$reader" ] || { echo "missing RGB666 framebuffer reader: $reader" >&2; exit 1; }
exec "$reader" /tmp/panel.raw
