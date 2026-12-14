#!/bin/sh
# 内存清点：谁占了 RAM，以及 /tmp (tmpfs) 里的测试残留。
echo "== meminfo"
head -5 /proc/meminfo
echo "== tmp files"
ls -l /tmp | head -30
du -sk /tmp 2>/dev/null
echo "== df tmp"
df -h /tmp 2>/dev/null | tail -2
echo "== top rss"
for d in /proc/[0-9]*; do
  r=$(sed -n 's/^VmRSS:[[:space:]]*\([0-9]*\).*/\1/p' $d/status 2>/dev/null)
  c=$(cat $d/comm 2>/dev/null)
  if [ -n "$r" ] && [ -n "$c" ]; then echo "$r $c"; fi
done | sort -rn | head -15
