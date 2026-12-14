#!/bin/sh
# Short route/seek smoke: Library -> first track -> player -> seek preview.
E=/usr/data/r3dev/qa-evinj
LOG=/usr/data/r3dev/qa-touch-events.log
: > "$LOG"
inj() { echo "CALL $*" >> "$LOG"; "$E" "$@" >> "$LOG" 2>&1; }
inj 240 620 240 250 280 14 40
sleep 3
inj 152 414 152 414 60 1 60
sleep 12
inj 240 250 240 250 60 1 60
sleep 3
inj 100 589 300 589 400 12 80
sleep 1
inj 300 589 150 589 400 12 80
sleep 2
inj 52 80 52 80 60 1 60
sleep 2
echo TOUCH_DONE >> "$LOG"
