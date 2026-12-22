#!/bin/sh
# QA 独立启动器。拒绝停止非本工具启动的进程。
[ -f /tmp/qa.env ] && . /tmp/qa.env

fail() { echo "QA_ERROR: $*" >&2; exit 4; }
checksum() { md5sum "$1" | awk '{print $1}'; }
verify() {
  [ -n "$1" ] && [ -n "$3" ] && [ "$(pidof "$4")" = "$1" ] &&
    [ "$(readlink "/proc/$1/exe")" = "$2" ] &&
    [ "$(checksum "/proc/$1/exe")" = "$3" ]
}
# Only the previous instance launched by this harness may be retired.
owner=/tmp/r3-qa-owner
case "$R3_BIN" in /usr/data/r3dev/r3player|/usr/data/r3dev/qa/r[0-9][0-9]/r3player|/usr/data/r3dev/qa/r[0-9][0-9][0-9]/r3player|/usr/data/r3dev/qa/baseline/r3player) ;; *) fail "unexpected binary" ;; esac
[ -x "$R3_BIN" ] && [ -n "$R3_EXPECT_MD5" ] &&
  [ "$(checksum "$R3_BIN")" = "$R3_EXPECT_MD5" ] || fail "build mismatch"
[ -z "$(pidof hiby_player)" ] || fail "stock UI already running"
[ ! -e "$R3_LOG" ] || fail "previous log exists"
[ ! -e "$R3_MEM" ] || fail "previous memory sample exists"
p=$(pidof r3player)
if [ -n "$p" ]; then
  [ -r "$owner" ] || fail "unowned player"
  read old exe md5 < "$owner" || fail "missing identity"
  [ "$p" = "$old" ] && verify "$p" "$exe" "$md5" r3player || fail "previous PID/exe/MD5"
  kill -TERM "$p" || fail "cannot stop previous QA run"
  for i in 1 2 3 4 5; do
    [ -z "$(pidof r3player)" ] && break
    sleep 1
  done
  [ -z "$(pidof r3player)" ] || fail "still draining writes"
fi
rm -f "$owner"
if [ -n "$R3_TOUCH_FILE" ]; then
  for f in /usr/data/r3dev/uxframes.csv /usr/data/r3dev/qa-touch-events.log /tmp/qa-stress20.csv; do
    [ ! -e "$f" ] || fail "archive prior evidence before reusing $f"
  done
fi

# 旧播放器已死，此时恢复配置不会被它的定时落盘覆盖。
if [ "$R3_RESTORE_CONFIG" = "1" ]; then
  for f in state.txt library.txt eq.conf home.conf ui.conf; do
    [ -s "/usr/data/r3dev/qa-original/$f" ] || fail "missing backup $f"
  done
  for f in state.txt library.txt eq.conf home.conf ui.conf; do
    cp "/usr/data/r3dev/qa-original/$f" "/usr/data/r3dev/$f" || fail "restore $f"
  done
fi
if [ "$R3_CLEAR_LIBRARY" = "1" ]; then
  rm -f /usr/data/r3dev/library.txt /usr/data/r3dev/library.txt.tmp
fi
if [ -n "$R3_STATE_SRC" ]; then
  cp "$R3_STATE_SRC" /usr/data/r3dev/state.txt || fail "state fixture"
fi
if [ -n "$R3_LIBRARY_SRC" ]; then
  if [ ! -f "$R3_LIBRARY_SRC" ]; then
    echo "QA_ERROR: R3_LIBRARY_SRC missing: $R3_LIBRARY_SRC"
    exit 3
  fi
  cp "$R3_LIBRARY_SRC" /usr/data/r3dev/library.txt || fail "library fixture"
  rm -f /usr/data/r3dev/library.txt.tmp
fi

# 内存不足时直接放弃本轮，避免把系统 OOM 当成产品问题。
avail=$(awk '/MemAvailable/{print $2}' /proc/meminfo)
echo "memavailable_kb=$avail"
if [ "$avail" -lt 12000 ]; then
  echo "QA_ERROR: MemAvailable ${avail}kB too low, abort run"
  exit 3
fi

# During long USB runs only. No blanking, display/CPU mode changes or saved
# brightness settings. Preserve the incoming value even on an interrupted run.
if [ "$R3_QA_LOW_LIGHT" = 1 ]; then
  light=/sys/class/backlight/backlight_pwm0/brightness
  target_light=30
  [ "$(cat "${light%/*}/max_brightness")" = 101 ] || fail "unknown backlight scale"
  before_light=$(cat "$light") || fail "read backlight"
  case "$before_light" in ''|*[!0-9]*) fail "invalid initial light" ;; esac
  [ "$before_light" -ge 1 ] && [ "$before_light" -le 100 ] || fail "invalid initial light"
  restore_light() {
    echo "$before_light" > "$light" &&
      [ "$(cat "$light")" = "$before_light" ] && echo "QA_LIGHT_RESTORED=$before_light"
  }
  trap 'restore_light || echo "QA_ERROR: restore light" >&2' EXIT
  echo "QA_LIGHT_BEFORE=$before_light"
fi
echo "=== stock ui warmup ==="
stock=/usr/bin/hiby_player
stock_md5=$(checksum "$stock")
setsid "$stock" < /dev/null > "${R3_QA_PRELOG:-/usr/data/r3dev/pre.log}" 2>&1 &
stock_pid=$!
sleep 12
verify "$stock_pid" "$stock" "$stock_md5" hiby_player || fail "warmup identity"
kill -TERM "$stock_pid" || fail "warmup stop"
sleep 2
[ -z "$(pidof hiby_player)" ] && [ -z "$(pidof r3player)" ] || fail "another player running"
for f in state.txt ui.conf library.txt eq.conf home.conf; do
  md5sum "/usr/data/r3dev/$f" || fail "config checksum"
done
if [ "$R3_QA_LOW_LIGHT" = 1 ]; then
  # Same minimum supported at launch for the baseline and both candidates.
  echo 30 > "$light" || fail "test light"
fi
echo "=== start player: ${R3_BIN:-/usr/data/r3dev/r3player} ==="
# qa.env 中的变量均已 export；不要把未设置的可选变量统一赋成空串，
# 程序用 var_os 判断开关，空字符串也会被视为“已设置”。
R3_SCRIPT="$1" setsid "$R3_BIN" </dev/null >> "${R3_LOG:-/usr/data/r3dev/player.log}" 2>&1 &

export R3_QA_PID=$!
if [ -n "$R3_MEM" ]; then
  (
    sleep 1
    p=$(pidof r3player)
    if [ "$p" = "$R3_QA_PID" ]; then
      setsid sh /tmp/qa-sample.sh "$p" "$R3_MEM" "${R3_SAMPLE_INTERVAL:-0.25}" >/dev/null 2>&1 &
    fi
  ) &
fi

if [ "$R3_QA_LOW_LIGHT" = 1 ] && [ "$R3_QA_DIM_BENCH" = 1 ]; then
  # Both players enforce a minimum of 30 on startup. Dim only after
  # startup, with the same total settling time in all four arms.
  [ "$R3_SETTLE" -ge 6 ] || fail "dim mode needs six seconds to settle"
  sleep 5
  [ "$(pidof r3player)" = "$R3_QA_PID" ] || fail "unexpected PID during settling"
  target_light=10
  echo "$target_light" > "$light" || fail "test light"
  sleep $((R3_SETTLE - 5))
else
  sleep ${R3_SETTLE:-6}
fi
verify "$R3_QA_PID" "$R3_BIN" "$R3_EXPECT_MD5" r3player || fail "startup identity"
if [ "$R3_QA_LOW_LIGHT" = 1 ]; then
  [ "$(cat "$light")" = "$target_light" ] || fail "test light changed"
  echo "QA_LIGHT_ACTIVE=$target_light"
fi
echo "$R3_QA_PID $R3_BIN $R3_EXPECT_MD5" > "$owner"
echo "instances=$(pidof r3player | wc -w) pids=$(pidof r3player)"
ps | grep r3player | grep -v grep

# 外部 evdev 场景在启动/曲库稳定后执行；每行是一条 qa-evinj 参数。
# 与 R3_SCRIPT 互斥，避免内部脚本和真实触摸混合。
if [ -n "$R3_TOUCH_FILE" ]; then
  echo "=== touch scenario: $R3_TOUCH_FILE ==="
  if [ -n "$R3_QA_INJECTOR" ]; then
    [ -x "$R3_QA_INJECTOR" ] && [ -n "$R3_QA_INJECTOR_MD5" ] &&
      [ "$(checksum "$R3_QA_INJECTOR")" = "$R3_QA_INJECTOR_MD5" ] || fail "injector mismatch"
  fi
  sh "$R3_TOUCH_FILE" || fail "touch script failed"
  echo "=== touch scenario done ==="
  # 脚本结束后导出完整 UX 环形缓冲；只有显式启用探针的候选安装了 SIGUSR1
  # 处理器。先核验 PID、路径和 MD5。
  if [ "$R3_UXPROBE" = "1" ]; then
    p=$(pidof r3player)
    [ "$p" = "$R3_QA_PID" ] && verify "$p" "$R3_BIN" "$R3_EXPECT_MD5" r3player || fail "export identity"
    if grep -q "uxprobe memory_cap=" "$R3_LOG"; then
      kill -USR1 "$p" || fail "export request"
      for i in 1 2 3 4 5 6 7 8 9 10; do
        grep -q 'uxframes exported .*dropped_after_cap=' "$R3_LOG" && break
        sleep 1
      done
      grep -q 'uxframes exported .*dropped_after_cap=' "$R3_LOG" || fail "UX export timeout"
      echo "=== ux export requested pid=$p ==="
    else
      fail "no UX signal handler"
    fi
  fi
fi
verify "$R3_QA_PID" "$R3_BIN" "$R3_EXPECT_MD5" r3player || fail "final identity"
if [ "$R3_QA_LOW_LIGHT" = 1 ]; then
  [ "$(cat "$light")" = "$target_light" ] || fail "test light changed during run"
  restore_light || fail "restore light"
  trap - EXIT
fi
echo QA_RUN_DONE
