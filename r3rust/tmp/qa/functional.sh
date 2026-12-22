#!/bin/sh
# Functional screenshots and verbose seek checks, never a performance input.
set -eu
E=$R3_QA_INJECTOR
S=$R3_QA_SHOTS
L=/usr/data/r3dev/qa-touch-events.log
case "$S" in /tmp/r3qa95/shots-*) ;; *) exit 4 ;; esac
echo "SCENE $R3_QA_CHECK" > "$L"
i=0
check() { [ "$(pidof r3player)" = "$R3_QA_PID" ] || exit 5; }
act() {
  check
  i=$((i+1))
  echo "CHECK $i $*" >> "$L"
  shift
  "$@" >> "$L" 2>&1
  sleep 1
}
tap() { act "$1" "$E" "$2" "$3" "$2" "$3" 70 1 70; }
shot() {
  check
  echo "SHOT $i $1" >> "$L"
  /tmp/r3qa95/fb-read "$S/screen" >> "$L"
  gzip -c "$S/screen" > "$S/$1.raw.gz"
  rm "$S/screen"
  cp /usr/data/r3dev/state.txt "$S/$1.txt"
}
act unlock "$E" 240 620 240 250 280 14 40
sleep 2
shot home
case "$R3_QA_CHECK" in
  cue)
    tap player 328 418
    shot restored
    tap play 240 660
    sleep 4
    shot track2
    tap queue 240 434
    shot queue
    tap close 429 150
    act scrub "$E" 100 589 300 589 480 24 80
    sleep 4
    shot scrub
    tap next 340 660
    sleep 3
    shot track3
    tap prev 140 660
    sleep 3
    shot previous
    tap next 340 660
    sleep 3
    tap flac 340 660
    sleep 4
    shot flac
    tap mp3 340 660
    sleep 4
    shot mp3
    tap pause 240 660
    sleep 2
    shot paused
    ;;
  gestures)
    T=$R3_QA_TRACE
    tap library 152 414
    sleep 10
    shot library
    # Capture down before moving away, while contact is still held.
    i=$((i+1))
    echo "CHECK $i cancel_hold $E 196 171 333 170 270 18 2000" >> "$L"
    "$E" 196 171 333 170 270 18 2000 >> "$L" 2>&1 &
    drag=$!
    sleep 1
    shot held
    wait "$drag"
    sleep 1
    shot cancelled
    act reverse "$T" 240 535 240 270 180 42 240 462 220 22 240 462 350 0
    shot reverse
    act vertical_edge "$T" 8 515 9 450 90 8 220 370 180 16 220 370 190 0
    shot vertical
    act fast "$E" 260 540 260 230 115 48 30
    shot fast
    act rubber "$E" 245 240 245 565 160 36 30
    shot rubber
    tap grid 196 171
    sleep 1
    tap album 88 310
    sleep 2
    shot detail
    act back_detail "$E" 6 385 358 388 300 24 60
    shot grid
    act back_home "$E" 6 354 389 355 290 24 60
    shot returned
    sleep 2
    shot settled
    ;;
  keyboard)
    tap library 152 414
    sleep 10
    tap keyboard 428 86
    shot cn
    tap d 130 543
    tap e 125 485
    tap n 332 601
    tap g 240 543
    shot pinyin
    tap cancel 425 320
    shot cancel
    tap keyboard 428 86
    tap d 130 543
    tap e 125 485
    tap n 332 601
    tap g 240 543
    tap z 102 601
    tap i 355 485
    tap q 33 485
    tap i 355 485
    shot candidates
    tap confirm 421 657
    sleep 3
    shot hanzi
    ;;
  *) exit 7 ;;
esac
echo TOUCH_DONE >> "$L"
