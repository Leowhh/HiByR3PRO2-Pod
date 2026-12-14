#!/bin/sh
# 每秒记录 r3player 的 RSS；越过三档阈值时各抓一份 status+smaps，用来看内存构成。
rm -f /tmp/rss.log /tmp/status?.txt /tmp/smaps?.txt
i=0
d1=0; d2=0; d3=0
while [ $i -lt 120 ]; do
  p=$(ps | awk '$NF ~ /r3player$/ {print $1; exit}')
  if [ -n "$p" ]; then
    r=$(awk '/VmRSS/{print $2}' /proc/$p/status 2>/dev/null)
    echo "$i rss=${r}kB" >> /tmp/rss.log
    if [ "$d1" = 0 ] && [ "$r" -gt 20000 ]; then
      cat /proc/$p/status > /tmp/status1.txt; cat /proc/$p/smaps > /tmp/smaps1.txt
      echo "$i dump1 rss=$r" >> /tmp/rss.log; d1=1
    fi
    if [ "$d2" = 0 ] && [ "$r" -gt 27000 ]; then
      cat /proc/$p/status > /tmp/status2.txt; cat /proc/$p/smaps > /tmp/smaps2.txt
      echo "$i dump2 rss=$r" >> /tmp/rss.log; d2=1
    fi
    if [ "$d3" = 0 ] && [ "$r" -gt 33000 ]; then
      cat /proc/$p/status > /tmp/status3.txt; cat /proc/$p/smaps > /tmp/smaps3.txt
      echo "$i dump3 rss=$r" >> /tmp/rss.log; d3=1
    fi
  else
    echo "$i dead" >> /tmp/rss.log
  fi
  i=$((i+1))
  sleep 1
done
