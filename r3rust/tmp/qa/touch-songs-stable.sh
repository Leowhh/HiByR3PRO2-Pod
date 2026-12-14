#!/bin/sh
# Real evdev songs scenario matching scene-songs-stable.txt. The default tab
# is Songs; avoid the baseline-sensitive explicit Songs tab coordinate.
E=/usr/data/r3dev/qa-evinj
LOG=/usr/data/r3dev/qa-touch-events.log
: > "$LOG"
inj() {
  echo "CALL $*" >> "$LOG"
  "$E" "$@" >> "$LOG" 2>&1
}
inj 240 620 240 250 280 14 40
sleep 3
inj 152 414 152 414 60 1 60
# Wait for cached library publication and initial row/index work.
sleep 14
i=0
while [ $i -lt 9 ]; do
  if [ $((i % 2)) -eq 0 ]; then
    inj 240 540 240 240 280 14 40
  else
    inj 240 240 240 540 280 14 40
  fi
  sleep 0.84
  i=$((i + 1))
done
i=0
while [ $i -lt 9 ]; do
  if [ $((i % 2)) -eq 0 ]; then
    inj 240 240 240 540 280 14 40
  else
    inj 240 540 240 240 280 14 40
  fi
  sleep 0.84
  i=$((i + 1))
done
echo "TOUCH_DONE" >> "$LOG"
