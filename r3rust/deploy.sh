#!/bin/sh
# Use the same checked update path and mandatory USB serial as the firmware.
set -eu
exec sh "$(dirname "$0")/../r3dev/display/deploy.sh" "$@"
