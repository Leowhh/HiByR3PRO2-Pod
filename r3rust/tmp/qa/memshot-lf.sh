#!/bin/sh
p=$(pidof r3player)
if [ -z "$p" ]; then
  echo "no r3player"
  exit 1
fi
echo "pid=$p"
grep -E 'VmRSS|VmData|Threads' /proc/$p/status
