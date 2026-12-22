#!/usr/bin/env python3
"""r3player 逐帧采集自动化：截图定位入口 -> 点击进入曲库 -> 滚动 -> 拉取 CSV。

使用设备已有 qa-evinj、fb-read 和 R3_UXPROBE 导出。
fb-read 需在重启后仍可用，路径可通过 R3_QA_FB_READ 指定。
用法：python qa-auto-collect.py <输出目录>
"""
import csv
import os
import shlex
import statistics
import subprocess
import sys
import time
from pathlib import Path

from fb_layout import PAGE_BYTES, capture_ok, rgb_at

ADB = r"C:\Program Files (x86)\pcsuite\adb_41\adb.exe"
EVINJ = "/usr/data/r3dev/qa-evinj"
FB_READ = os.getenv("R3_QA_FB_READ") or "/usr/data/r3dev/fb-read"


def adb(*args, timeout=60):
    for _ in range(5):
        try:
            r = subprocess.run([ADB, *args], capture_output=True, text=True, timeout=timeout)
            if r.returncode == 0:
                return r.stdout
            err = (r.stderr or "") + (r.stdout or "")
            if "closed" not in err and "not found" not in err and "no devices" not in err:
                return ""
        except subprocess.TimeoutExpired:
            pass
        time.sleep(2)
        subprocess.run([ADB, "reconnect", "device"], capture_output=True, timeout=30)
    return ""


def shell(cmd, timeout=60):
    return adb("shell", cmd, timeout=timeout)


def wait_shell(limit=90):
    end = time.time() + limit
    while time.time() < end:
        if "OK" in shell("echo OK"):
            return True
        time.sleep(3)
    return False


def dump_rgb(outdir, tag, tries=8):
    """抓取当前显示的 XRGB8888 页，拒绝未完成的截屏与旧文件。"""
    local = Path(outdir) / f"fb-{tag}.raw"
    remote = "/tmp/qa-fb.raw"
    for _ in range(tries):
        info = shell(f"sync; sleep 1; {shlex.quote(FB_READ)} {remote}")
        if capture_ok(info):
            partial = local.with_suffix(".raw.part")
            partial.unlink(missing_ok=True)
            adb("pull", remote, str(partial), timeout=60)
            if partial.is_file() and partial.stat().st_size == PAGE_BYTES:
                data = partial.read_bytes()
                partial.replace(local)
                return data
            partial.unlink(missing_ok=True)
        time.sleep(1)
        subprocess.run([ADB, "reconnect", "device"], capture_output=True, timeout=30)
    return None


def is_red(c):
    r, g, b = c
    return r > 150 and g < 100 and b < 100


def find_music_row(data):
    """在左侧图标列找最上方的红色图标行，返回其中心 y。"""
    rows = []
    for y in range(100, 660):
        hits = sum(1 for x in range(28, 96, 4) if is_red(rgb_at(data, x, y)))
        if hits >= 6:
            rows.append(y)
    if not rows:
        return None
    # 第一段连续区间
    start = rows[0]
    end = start
    for y in rows[1:]:
        if y - end <= 3:
            end = y
        else:
            break
    return (start + end) // 2


def in_library(data):
    """曲库页左侧有红色播放三角（约 40,212），抽屉页该处是橙色听书图标。"""
    hits = sum(1 for x in range(20, 110, 3) for y in range(196, 232, 3) if is_red(rgb_at(data, x, y)))
    return hits >= 12


def tap(x, y):
    shell(f"{EVINJ} {x} {y} {x} {y} 60 1 40", timeout=30)


def drag(x0, y0, x1, y1, ms=420, steps=24):
    shell(f"{EVINJ} {x0} {y0} {x1} {y1} {ms} {steps} 40", timeout=40)


def main():
    if len(sys.argv) > 2 and sys.argv[1] == "--analyze":
        analyze(Path(sys.argv[2]), sys.argv[3] if len(sys.argv) > 3 else "1")
        return 0
    outdir = Path(sys.argv[1] if len(sys.argv) > 1 else ".")
    scenario = sys.argv[2] if len(sys.argv) > 2 else "library"
    outdir.mkdir(parents=True, exist_ok=True)
    if not wait_shell():
        print("FAIL: adb shell 不可用")
        return 2
    shell("kill -9 $(pidof r3player.bin) 2>/dev/null; rm -f /tmp/frames-r142.csv; echo K")
    print("reboot")
    adb("reboot", timeout=30)
    time.sleep(20)
    if not wait_shell(120):
        print("FAIL: 重启后 adb 不可用")
        return 2
    # 等扫描与首帧完成
    time.sleep(16)

    if scenario == "home":
        # 先上滑解锁：锁屏也会画桌面，但在锁屏上横滑只是重绘，测不到翻页。
        drag(240, 620, 240, 250, 280, 14)
        time.sleep(3)
        data = dump_rgb(outdir, "home")
        print("home frame", "ok" if data else "missing")
        # 桌面左右翻页：连续横向拖拽，中间不留空转。
        strokes = []
        for i in range(20):
            if i % 2 == 0:
                strokes.append(f"{EVINJ} 430 360 50 360 480 24 0")
            else:
                strokes.append(f"{EVINJ} 50 360 430 360 480 24 0")
        print("paging start", flush=True)
        shell("; ".join(strokes), timeout=180)
        print("paging done", flush=True)
    else:
        opened = False
        for attempt in range(4):
            drag(240, 600, 240, 300, 300, 18)  # 上滑打开“全部应用”
            time.sleep(2)
            data = dump_rgb(outdir, f"drawer{attempt}")
            if not data:
                continue
            y = find_music_row(data)
            print(f"attempt={attempt} music_row_y={y}")
            if y is None:
                continue
            tap(200, y)
            time.sleep(3)
            data = dump_rgb(outdir, f"lib{attempt}")
            if data and in_library(data):
                print("entered library")
                opened = True
                break
            # 未进入则退回重试
            shell("input keyevent 4", timeout=20)
            time.sleep(1)
        if not opened:
            print("FAIL: 未能进入曲库")
            return 3

        # 滚动采集：连续拖拽，用一次 adb shell 顺序跑完，避免每次调用间的
        # 数百毫秒空转被误算成掉帧（旧版 sleep 0.55s 就是这么产生假阳性的）。
        strokes = []
        for i in range(20):
            if i % 2 == 0:
                strokes.append(f"{EVINJ} 240 600 240 220 480 24 0")
            else:
                strokes.append(f"{EVINJ} 240 220 240 600 480 24 0")
        print("scroll start", flush=True)
        shell("; ".join(strokes), timeout=180)
        print("scroll done", flush=True)

    # 等待导出并拉取
    csv_path = outdir / "frames-auto.csv"
    for _ in range(30):
        time.sleep(5)
        if "HAVE" in shell("test -s /tmp/frames-r142.csv && echo HAVE"):
            adb("pull", "/tmp/frames-r142.csv", str(csv_path), timeout=60)
            if csv_path.exists() and csv_path.stat().st_size > 1000:
                print("csv pulled", flush=True)
                break
    if not csv_path.exists():
        print("FAIL: 未取到 CSV")
        return 4

    analyze(csv_path, "0" if scenario == "home" else "1")
    return 0


def analyze(csv_path, route="1"):
    rows = list(csv.DictReader(csv_path.open(encoding="utf-8")))
    # 只统计“手势进行中”的相邻两帧：phase 2=move、4=fling。手势结束后 UI
    # 停止重绘，这段时间间隔不能算作掉帧。
    moving = lambda r: r.get("gesture_phase") in ("2", "4")
    lib = [
        r
        for prev, r in zip(rows, rows[1:])
        if r.get("route_code") == route
        and prev.get("route_code") == route
        and moving(prev)
        and moving(r)
        and int(r["since_present_us"] or 0) > 0
    ]
    vals = sorted(int(r["since_present_us"]) for r in lib)
    all_lib = [
        int(r["since_present_us"])
        for r in rows
        if r.get("route_code") == route and int(r["since_present_us"] or 0) > 0
    ]
    routes = {}
    for r in rows:
        routes[r.get("route_code")] = routes.get(r.get("route_code"), 0) + 1
    print(f"rows={len(rows)} library_intervals={len(vals)} all_library={len(all_lib)}")
    print("route_rows=" + ",".join(f"{k}:{v}" for k, v in sorted(routes.items())))
    if lib:
        lefts = sorted({int(r["home_left_px"]) for r in lib})
        print(
            "home_left_min=%d max=%d distinct=%d"
            % (lefts[0], lefts[-1], len(lefts))
        )
    # 路由切换帧：首帧往往包含整页重绘，是“首次绘制长帧”的来源。
    for prev, r in zip(rows, rows[1:]):
        if prev.get("route_code") != r.get("route_code"):
            print(
                "ROUTE %s->%s seq=%s iv=%s draw=%s present=%s total=%s"
                % (
                    prev.get("route_code"),
                    r.get("route_code"),
                    r["seq"],
                    r["since_present_us"],
                    r["draw_us"],
                    r["present_us"],
                    r["total_to_flip_return_us"],
                )
            )
    slow = sorted(rows, key=lambda r: int(r["total_to_flip_return_us"] or 0))[-5:]
    for r in slow:
        print(
            "SLOWEST seq=%s route=%s total=%s draw=%s present=%s loop=%s"
            % (
                r["seq"],
                r["route_code"],
                r["total_to_flip_return_us"],
                r["draw_us"],
                r["present_us"],
                r["prior_to_loop_us"],
            )
        )
    if vals:
        draw = sorted(int(r["draw_us"]) for r in lib)
        pres = sorted(int(r["present_us"]) for r in lib)
        print(
            "p50=%d p95=%d p99=%d max=%d over60=%d over55=%d over16500=%d"
            % (
                statistics.median(vals),
                vals[int(len(vals) * 0.95)],
                vals[min(len(vals) - 1, int(len(vals) * 0.99))],
                vals[-1],
                sum(1 for v in vals if v > 16667),
                sum(1 for v in vals if v > 18182),
                sum(1 for v in vals if v > 16500),
            )
        )
        print(
            "draw p50=%d p95=%d max=%d | present p50=%d p95=%d p99=%d max=%d"
            % (
                statistics.median(draw),
                draw[int(len(draw) * 0.95)],
                draw[-1],
                statistics.median(pres),
                pres[int(len(pres) * 0.95)],
                pres[min(len(pres) - 1, int(len(pres) * 0.99))],
                pres[-1],
            )
        )
        for r in lib:
            iv = int(r["since_present_us"])
            if iv > 16667:
                print(
                    "VIOLATION seq=%s iv=%d draw=%s present=%s wake=%s phase=%s moves=%s x=%s y=%s scroll=%s"
                    % (
                        r["seq"],
                        iv,
                        r["draw_us"],
                        r["present_us"],
                        r["wake_code"],
                        r["gesture_phase"],
                        r["gesture_moves"],
                        r["touch_x"],
                        r["touch_y"],
                        r["scroll_px"],
                    )
                )


if __name__ == "__main__":
    raise SystemExit(main())
