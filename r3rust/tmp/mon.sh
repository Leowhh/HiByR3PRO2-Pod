#!/bin/sh
# 每秒记录 r3player 的 RSS，用于定位内存跳变。
rm -f /tmp/rss.log
i=0
while [ $i -lt 90 ]; do
  p=$(ps | awk '$NF ~ /r3player$/ {print $1; exit}')
  if [ -n "$p" ]; then
    r=$(awk '/VmRSS/{print $2}' /proc/$p/status 2>/dev/null)
    echo "$i rss=${r}kB" >> /tmp/rss.log
  else
    echo "$i dead" >> /tmp/rss.log
  fi
  i=$((i+1))
  sleep 1
done
