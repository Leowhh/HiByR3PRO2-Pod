#!/bin/sh
# Compatibility entry for existing checkout commands. Export scripts/stress113.sh for standalone use.
exec sh "$(dirname "$0")/scripts/stress113.sh" "$@"
