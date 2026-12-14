#!/bin/sh
# 取回监控结果：RSS 曲线、三档 smaps 的按映射汇总、播放器日志尾部与 OOM 记录。
cd /tmp
echo "=== rss.log ==="
tr '\n' ' ' < rss.log
echo
for n in 1 2 3; do
  if [ -f smaps$n.txt ]; then
    echo "=== status$n ==="
    grep -E 'VmPeak|VmSize|VmRSS|VmData|VmStk|VmExe|Threads' status$n.txt | tr '\n' ' '
    echo
    echo "=== smaps$n by mapping (kB rss) ==="
    awk '/^[0-9a-f]+-[0-9a-f]+ /{ path=$6; if (path=="") path="[anon]"; perm=$2 } /^Rss:/{ rss[path " " perm]+=$2; total+=$2 } END{ for (p in rss) print rss[p], p; print total, "TOTAL" }' smaps$n.txt | sort -rn | head -16
  fi
done
echo "=== player.log tail ==="
tail -n 12 /usr/data/r3dev/player.log
echo "=== dmesg oom ==="
dmesg | grep -E 'oom|Killed|anon-rss' | tail -n 6
