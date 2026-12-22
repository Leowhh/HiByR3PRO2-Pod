#!/bin/sh
# R3_SCENE selects an labelled five-tab evdev trace on both builds.
# One action per injector call. No fractional BusyBox sleep.
set -eu
E=${R3_QA_INJECTOR:-/usr/data/r3dev/qa-evinj}
LOG=/usr/data/r3dev/qa-touch-events.log
MEM=/tmp/qa-stress20.csv
scene=${R3_SCENE:-stress}
case "$scene" in songs|albums|search|transition|stress|input100) ;; *) exit 2 ;; esac
plan=0
if [ "${1:-}" = --plan ]; then
  plan=1
  LOG=/dev/stdout
  sleep() { :; }
else
  p=$(pidof r3player)
  [ "$p" = "$R3_QA_PID" ] || exit 3
fi
echo "SCENE $scene" > "$LOG"
drags=18
seek_ms=480
seek_steps=24
if [ "${R3_QA_EXTENDED:-0}" = 1 ]; then
  case "$scene" in songs|albums|search|transition) ;; *) exit 2 ;; esac
  echo "EXTENDED_V3" >> "$LOG"
  drags=28
  seek_ms=3600
  seek_steps=180
fi
if [ "$scene" = transition ]; then echo "TRANSITION_V2" >> "$LOG"; fi
round=0
id=0
inj() {
  id=$((id + 1))
  name=$1
  shift
  echo "ACTION $id $round $name $*" >> "$LOG"
  if [ "$plan" = 0 ]; then "$E" "$@" >> "$LOG" 2>&1; fi
  sleep 1
}
tap() { inj "$1" "$2" "$3" "$2" "$3" 60 1 60; }
search() {
  tap keyboard 428 86
  # Empty library searches start in numeric mode. Switch to QWERTY
  # pinyin first, then use its ABC key for the literal query "dzq".
  tap pinyin 40 659
  tap english 40 659
  tap d 130 543
  tap z 102 601
  tap q 33 485
  tap publish 421 657
  sleep 1
}
scroll() {
  # Alternate direction so the short dzq list can actually move.
  if [ $((i % 2)) -eq 1 ]; then
    inj "$1" 240 540 240 250 420 24 40
  else
    inj "$1" 240 250 240 540 420 24 40
  fi
}
inj unlock 240 620 240 250 280 14 40
sleep 2
if [ "$scene" = stress ]; then
  if [ "$plan" = 0 ]; then echo "round,uptime_s,rss_kb,hwm_kb,vmdata_kb,threads" > "$MEM"; fi
  rounds=20
elif [ "$scene" = transition ]; then
  rounds=5
else
  rounds=1
fi
round=1
while [ "$round" -le "$rounds" ]; do
  [ "$plan" = 1 ] || [ "$(pidof r3player)" = "$p" ] || exit 3
  tap library 152 414
  if [ "$round" -eq 1 ]; then sleep 12; fi
  case "$scene" in
    songs|albums|search)
      if [ "$scene" = albums ]; then tap grid 149 171; sleep 2; fi
      if [ "$scene" = search ]; then search; fi
      i=1
      while [ "$i" -le "$drags" ]; do scroll "$scene"; i=$((i+1)); done
      ;;
    input100)
      inj input100 240 550 240 250 1700 100 40
      ;;
    transition)
      tap grid 149 171
      sleep 2
      tap detail 88 310
      sleep 1
      tap back_detail 52 100
      # Older builds return to songs. New builds return to the originating
      # album grid. Explicitly establish the same 5015-song playback source.
      tap songs_tab 60 171
      tap play 240 250
      sleep 3
      inj seek 100 589 300 589 "$seek_ms" "$seek_steps" 80
      sleep 2
      tap back_player 52 80
      inj home 240 708 240 461 180 12 30
      ;;
    stress)
      i=1
      scroll songs
      # Reveal navigation before touching the tabs or back button.
      inj songs 240 260 240 360 240 12 40
      tap grid 149 171
      sleep 1
      scroll albums
      # Reveal navigation before touching the tabs or back button.
      inj albums 240 260 240 360 240 12 40
      tap songs_tab 76 171
      search
      scroll search
      # Reveal navigation before touching the tabs or back button.
      inj search 240 260 240 360 240 12 40
      tap clear_query 52 100
      inj home 240 708 240 461 180 12 30
      if [ "$plan" = 0 ]; then
      [ "$(pidof r3player)" = "$p" ] || exit 3
      up=$(cut -d' ' -f1 /proc/uptime)
      awk -v r="$round" -v t="$up" '/VmRSS:/{rss=$2} /VmHWM:/{hwm=$2} /VmData:/{data=$2} /Threads:/{thr=$2}
          END {if(!rss || !hwm || !data || !thr) exit 4; print r "," t "," rss "," hwm "," data "," thr}' "/proc/$p/status" >> "$MEM"
      fi
      ;;
  esac
  echo "ROUND_DONE=$round" >> "$LOG"
  round=$((round+1))
done
echo TOUCH_DONE >> "$LOG"
