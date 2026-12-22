#!/bin/sh
# Host entry for the single LYRA OS release. No development overlay is packed.
set -eu
[ "$#" -eq 0 ] || { echo 'usage: sh r3dev/build.sh' >&2; exit 2; }
exec sh "$(dirname "$0")/display/package.sh"
