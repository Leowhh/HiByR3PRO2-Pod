#!/bin/sh
# 外部 evdev 冒烟：解锁、进入曲库、六次上下交替滑动。
E=/usr/data/r3dev/qa-evinj
$E 240 620 240 250 280 14 40
sleep 2
$E 152 414 152 414 60 1 60
sleep 3
i=0
while [ $i -lt 6 ]; do
  if [ $((i % 2)) -eq 0 ]; then
    $E 240 540 240 240 280 14 40
  else
    $E 240 240 240 540 280 14 40
  fi
  sleep 1
  i=$((i + 1))
done
