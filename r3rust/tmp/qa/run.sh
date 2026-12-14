#!/bin/sh
# QA 专用启动脚本：保持与原 run.sh 相同的“停包装 -> 原厂 UI 预热 -> 起播放器”顺序。
# 额外从 /tmp/qa.env 读取测试变量；测试结束后恢复原设备脚本。
[ -f /tmp/qa.env ] && . /tmp/qa.env

for p in $(ps | awk '$NF ~ /hiby_player.sh/ {print $1}'); do kill -9 $p; done
# 只停止 exe 明确属于 QA 候选/基线的 PID；发现其他 r3player 实例时失败关闭，
# 不做无差别 killall，避免误杀用户正式播放器或其他测试实例。
allowed_a="/usr/data/r3dev/r3player"
allowed_b="/usr/data/r3dev/qa/baseline/r3player"
for p in $(pidof r3player 2>/dev/null); do
  exe=$(readlink /proc/$p/exe 2>/dev/null)
  if [ "$exe" = "$R3_BIN" ] || [ "$exe" = "$allowed_a" ] || [ "$exe" = "$allowed_b" ]; then
    kill -TERM $p 2>/dev/null
  else
    echo "QA_ERROR: unexpected r3player pid=$p exe=$exe"
    exit 4
  fi
done
sleep 2
for p in $(pidof r3player 2>/dev/null); do
  exe=$(readlink /proc/$p/exe 2>/dev/null)
  if [ "$exe" = "$R3_BIN" ] || [ "$exe" = "$allowed_a" ] || [ "$exe" = "$allowed_b" ]; then
    kill -KILL $p 2>/dev/null
  else
    echo "QA_ERROR: unexpected surviving r3player pid=$p exe=$exe"
    exit 4
  fi
done
sleep 1
if [ -n "$(pidof r3player)" ]; then
  echo "QA_ERROR: r3player still alive before start"
  exit 4
fi

# 旧播放器已死，此时恢复配置不会被它的定时落盘覆盖。
if [ "$R3_RESTORE_CONFIG" = "1" ]; then
  for f in state.txt library.txt eq.conf home.conf ui.conf; do
    if [ -f /usr/data/r3dev/qa-original/$f ]; then
      cp /usr/data/r3dev/qa-original/$f /usr/data/r3dev/$f
    fi
  done
fi
if [ "$R3_CLEAR_LIBRARY" = "1" ]; then
  rm -f /usr/data/r3dev/library.txt /usr/data/r3dev/library.txt.tmp
fi
if [ -n "$R3_STATE_SRC" ]; then
  cp "$R3_STATE_SRC" /usr/data/r3dev/state.txt
fi
if [ -n "$R3_LIBRARY_SRC" ]; then
  if [ ! -f "$R3_LIBRARY_SRC" ]; then
    echo "QA_ERROR: R3_LIBRARY_SRC missing: $R3_LIBRARY_SRC"
    exit 3
  fi
  cp "$R3_LIBRARY_SRC" /usr/data/r3dev/library.txt
  rm -f /usr/data/r3dev/library.txt.tmp
fi

# 内存不足时直接放弃本轮，避免把系统 OOM 当成产品问题。
avail=$(awk '/MemAvailable/{print $2}' /proc/meminfo)
echo "memavailable_kb=$avail"
if [ "$avail" -lt 12000 ]; then
  echo "QA_ERROR: MemAvailable ${avail}kB too low, abort run"
  exit 3
fi

echo "=== stock ui warmup ==="
(setsid /usr/bin/hiby_player > /usr/data/r3dev/pre.log 2>&1 &)
sleep 12
killall -9 hiby_player 2>/dev/null
sleep 2
echo "=== start player: ${R3_BIN:-/usr/data/r3dev/r3player} ==="
# qa.env 中的变量均已 export；不要把未设置的可选变量统一赋成空串，
# 程序用 var_os 判断开关，空字符串也会被视为“已设置”。
R3_SCRIPT="$1" setsid ${R3_BIN:-/usr/data/r3dev/r3player} >> ${R3_LOG:-/usr/data/r3dev/player.log} 2>&1 &

if [ -n "$R3_MEM" ]; then
  (
    sleep 1
    p=$(pidof r3player)
    if [ -n "$p" ]; then
      setsid sh /tmp/qa-sample.sh "$p" "$R3_MEM" "${R3_SAMPLE_INTERVAL:-0.25}" >/dev/null 2>&1 &
    fi
  ) &
fi

sleep ${R3_SETTLE:-6}
echo "instances=$(pidof r3player | wc -w) pids=$(pidof r3player)"
ps | grep r3player | grep -v grep

# 外部 evdev 场景在启动/曲库稳定后执行；每行是一条 qa-evinj 参数。
# 与 R3_SCRIPT 互斥，避免内部脚本和真实触摸混合。
if [ -n "$R3_TOUCH_FILE" ]; then
  echo "=== touch scenario: $R3_TOUCH_FILE ==="
  sh "$R3_TOUCH_FILE"
  echo "=== touch scenario done ==="
  # 脚本结束后导出完整 UX 环形缓冲；只有显式启用探针的候选安装了 SIGUSR1
  # 处理器。kill -0 先核验 PID 仍存在，避免向已退出的 PID 误发信号。
  if [ "$R3_UXPROBE" = "1" ]; then
    p=$(pidof r3player)
    if [ -n "$p" ] && kill -0 "$p" 2>/dev/null; then
      kill -USR1 "$p"
      sleep 2
      echo "=== ux export requested pid=$p ==="
    fi
  fi
fi
