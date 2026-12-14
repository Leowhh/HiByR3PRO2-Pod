#!/bin/sh
# Real evdev songs scenario: unlock, open library, ensure Songs, then
# eight upward and eight downward drag/fling gestures. No internal Script.
E=/usr/data/r3dev/qa-evinj
LOG=/usr/data/r3dev/qa-touch-events.log
: > "$LOG"
inj() {
  echo "CALL $*" >> "$LOG"
  "$E" "$@" >> "$LOG" 2>&1
}
inj 240 620 240 250 280 14 40
sleep 2
inj 152 414 152 414 60 1 60
sleep 3
inj 76 171 76 171 60 1 60
sleep 2
i=0
while [ $i -lt 8 ]; do
  inj 240 560 240 260 360 18 50
  sleep 1
  i=$((i + 1))
done
i=0
while [ $i -lt 8 ]; do
  inj 240 260 240 560 360 18 50
  sleep 1
  i=$((i + 1))
done
echo "TOUCH_DONE" >> "$LOG"
