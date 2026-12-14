#!/bin/sh
# 紧轮询新启动的 r3player 的 RSS（不 sleep），越过阈值时抓一份 maps（只读 VMA 列表，很快），
# 目标是在内存涨到一半时拿到快照。只在排查 OOM 时用。
rm -f /tmp/rss3.log /tmp/maps?.txt /tmp/status3.txt
# 等旧进程被 run.sh 杀掉，再等新进程出现
while [ -n "$(pidof r3player)" ]; do sleep 1; done
p=""
while [ -z "$p" ]; do p=$(pidof r3player); sleep 1; done
echo "pid=$p" >> /tmp/rss3.log
n=0; d=0
while [ -d /proc/$p ] && [ $n -lt 6000 ]; do
  r=$(awk '/VmRSS/{print $2}' /proc/$p/status)
  n=$((n+1))
  if [ $((n % 25)) = 0 ]; then echo "$n rss=$r" >> /tmp/rss3.log; fi
  if [ "$d" = 0 ] && [ "$r" -gt 19000 ]; then cat /proc/$p/maps > /tmp/maps1.txt; cp /proc/$p/status /tmp/status3.txt; echo "dump1 n=$n rss=$r" >> /tmp/rss3.log; d=1; fi
  if [ "$d" = 1 ] && [ "$r" -gt 24000 ]; then cat /proc/$p/maps > /tmp/maps2.txt; echo "dump2 n=$n rss=$r" >> /tmp/rss3.log; d=2; fi
  if [ "$d" = 2 ] && [ "$r" -gt 29000 ]; then cat /proc/$p/maps > /tmp/maps3.txt; echo "dump3 n=$n rss=$r" >> /tmp/rss3.log; d=3; fi
  if [ "$d" = 3 ] && [ "$r" -gt 34000 ]; then cat /proc/$p/maps > /tmp/maps4.txt; echo "dump4 n=$n rss=$r" >> /tmp/rss3.log; d=4; fi
done
echo "dead n=$n" >> /tmp/rss3.log
