#!/bin/sh
# 播放器入口与外部看门狗。
#
# 原厂启动包装（/usr/bin/hiby_player.sh）调用的就是这个脚本：它拉起播放器、
# 盯着播放器自己写的界面心跳，界面卡死时只重启播放器，不重启系统、不动 ADB。
# 只有连续快速失败才退出，让原厂包装按原有逻辑回退原厂界面并重启设备。
#
# 心跳文件由播放器的 system/watchdog.rs 写，这里只读，不改它的内容。
# 部署位置：/usr/data/r3dev/r3player（原厂包装固定从这个路径拉起）。
set -u

D=/usr/data/r3dev
BIN=$D/r3player.bin
BEAT=$D/heartbeat
SLEEP=$D/suspended   # 播放器进入内核休眠时放的标记（system/standby.rs 的 MARKER）
LOG=$D/supervisor.log
LIMIT=20          # 与 watchdog.rs 的 LIMIT_S 一致：停跳这么久就当界面卡死
POLL=2
FAIL_LIMIT=5      # 连续这么多次“启动很快就退出”就交回原厂包装
RUN_OK=20         # 跑过这么久才算一次成功的启动

# 沿用现有的帧探针开关；改这里会改变测量行为。
export R3_UXPROBE=1
export R3_UX_DUMP=/tmp/frames-r142.csv
export R3_UX_DUMP_AT=110000

log() { echo "$(date '+%m-%d %H:%M:%S') $*" >>"$LOG"; }
now() { cut -d. -f1 /proc/uptime 2>/dev/null || echo 0; }

fails=0
while :; do
    started=$(now)
    "$BIN" >>/tmp/r142-run.log 2>&1 &
    pid=$!
    log "start pid=$pid"
    hung=0
    asleep=0
    grace=0
    while kill -0 "$pid" 2>/dev/null; do
        sleep $POLL
        kill -0 "$pid" 2>/dev/null || break
        # 播放器进入内核休眠期间整个用户态都冻结，心跳必然停跳：
        # 看到标记就暂停判死；醒来删掉标记后再留 LIMIT 秒宽限等新心跳。
        if [ -e "$SLEEP" ]; then
            if [ "$asleep" != 1 ]; then
                asleep=1
                log "suspend pid=$pid"
            fi
            continue
        fi
        if [ "$asleep" = 1 ]; then
            asleep=0
            grace=$(( $(now) + LIMIT ))
            log "resume pid=$pid"
        fi
        # 启动后 LIMIT 秒内不判卡死，慢启动不该被自己杀掉。
        [ $(( $(now) - started )) -lt $LIMIT ] && continue
        [ $(now) -lt "$grace" ] && continue
        beat=$(sed -n 's/^uptime=//p' "$BEAT" 2>/dev/null | head -1)
        case "$beat" in ''|*[!0-9]*) beat=0 ;; esac
        # 这次启动之后没有心跳，或心跳已经超过 LIMIT 没更新，都算卡死。
        if [ "$beat" -lt "$started" ] || [ $(( $(now) - beat )) -ge $LIMIT ]; then
            log "hang pid=$pid beat=$beat now=$(now)"
            kill -9 "$pid" 2>/dev/null
            hung=1
            break
        fi
    done
    wait "$pid" 2>/dev/null
    rc=$?
    ran=$(( $(now) - started ))
    if [ "$hung" = 1 ]; then
        log "restart after hang rc=$rc ran=${ran}s"
        fails=0
        sleep 1
        continue
    fi
    log "exit rc=$rc ran=${ran}s"
    # 正常退出（收到 SIGTERM 收尾）交给原厂包装：它会重启设备，这是预期行为。
    [ "$rc" -eq 0 ] && exit 0
    if [ "$ran" -ge "$RUN_OK" ]; then fails=0; else fails=$((fails + 1)); fi
    if [ "$fails" -ge "$FAIL_LIMIT" ]; then
        log "give up after $fails early exits"
        exit 1
    fi
    sleep 1
done
