#!/bin/sh
# Real evdev dzq search and alternating result-list scroll.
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
# Wait for full library publication before opening search.
sleep 10
inj 428 86 428 86 60 1 60
sleep 0.7
# Switch the on-screen keyboard from Chinese composition to English.
inj 40 659 40 659 60 1 60
sleep 0.4
inj 130 543 130 543 60 1 60
sleep 0.35
inj 102 601 102 601 60 1 60
sleep 0.35
inj 33 485 33 485 60 1 60
sleep 0.7
inj 421 657 421 657 60 1 60
sleep 1.2
i=0
while [ $i -lt 16 ]; do
  if [ $((i % 2)) -eq 0 ]; then
    inj 240 540 240 240 280 14 40
  else
    inj 240 240 240 540 280 14 40
  fi
  sleep 0.84
  i=$((i + 1))
done
echo "TOUCH_DONE" >> "$LOG"
