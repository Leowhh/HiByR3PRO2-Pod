#!/usr/bin/env python3
"""Summarize R3 uxframes.csv without mixing idle waits into acceptance windows.

The strict interval is the exact 62.000 Hz panel period (16129 us), derived from
htotal=610, vtotal=810 and pixclock=30634200 Hz. Percentiles use nearest rank.
A window must be supplied by the scenario harness for a formal result. Without
--start-ms/--end-ms, all rows are diagnostic only unless --all-is-interaction
is explicitly present.
"""

import argparse
import csv
import json
import math
import re
from pathlib import Path

PERIOD_US = 16129
REQUIRED = {
    "seq", "now_ms", "since_present_us", "input_events",
    "input_to_flip_return_us", "draw_us", "present_us", "poller_us",
    "scan_us", "route_code", "animating", "dirty", "wake_code",
}


def num(row, key, default=0):
    try:
        value = int(row.get(key, ""))
        return value if value >= 0 else default
    except (TypeError, ValueError):
        return default


def percentile(values, p):
    if not values:
        return None
    values = sorted(values)
    index = max(0, math.ceil(p * len(values)) - 1)
    return values[index]


def distribution(values):
    if not values:
        return {"n": 0, "p50_us": None, "p95_us": None,
                "p99_us": None, "max_us": None}
    return {
        "n": len(values),
        "p50_us": percentile(values, 0.50),
        "p95_us": percentile(values, 0.95),
        "p99_us": percentile(values, 0.99),
        "max_us": max(values),
    }


def summarize(csv_path, start_ms, end_ms, routes, min_frames,
              period_us, all_is_interaction, active_only):
    raw = list(csv.DictReader(csv_path.open("r", encoding="utf-8", newline="")))
    if not raw or not raw[0] or not REQUIRED.issubset(raw[0]):
        missing = sorted(REQUIRED - set(raw[0] if raw and raw[0] else {}))
        raise SystemExit(f"unsupported CSV; missing columns: {missing}")

    valid = []
    malformed = 0
    for row in raw:
        if None in row or any(row.get(k) in (None, "") for k in REQUIRED):
            malformed += 1
            continue
        now = num(row, "now_ms", -1)
        if now < 0:
            malformed += 1
            continue
        if start_ms is not None and now < start_ms:
            continue
        if end_ms is not None and now > end_ms:
            continue
        route = num(row, "route_code", -1)
        if routes and route not in routes:
            continue
        valid.append(row)

    segments = []
    selected = []
    if active_only:
        # 每个 episode 只含连续 input/animating 呈现帧。首帧的 since_present
        # 是操作前的空闲时间，尾后延迟 dirty 帧也不属于该次拖动/惯性。
        current = []
        for row in valid:
            active = num(row, "input_events") > 0 or num(row, "animating") > 0
            if active:
                if current and num(row, "seq") != num(current[-1], "seq") + 1:
                    if len(current) > 1:
                        segments.append(current)
                    current = []
                current.append(row)
            elif current:
                if len(current) > 1:
                    segments.append(current)
                current = []
        if len(current) > 1:
            segments.append(current)
        for segment in segments:
            selected.extend(segment)
        intervals = []
        for segment in segments:
            # A new touch can arrive after the previous fling has stopped
            # producing frames.  Its first row starts a new interaction; its
            # since_present_us measures intentional idle between gestures,
            # not a missed presentation interval inside that gesture.
            for previous, row in zip(segment, segment[1:]):
                new_touch = num(row, "wake_code") == 0 and num(row, "input_events") > 0 \
                    and num(previous, "input_events") == 0
                if not new_touch:
                    intervals.append(num(row, "since_present_us"))
    else:
        selected = valid
        intervals = [num(r, "since_present_us") for r in valid[1:]]
    latency = [num(r, "input_to_flip_return_us", -1) for r in selected]
    latency = [v for v in latency if v >= 0]
    input_frames = sum(num(r, "input_events") > 0 for r in valid)
    anim_frames = sum(num(r, "animating") > 0 for r in valid)

    stages = {}
    for key in ("draw_us", "present_us", "poller_us", "scan_us",
                "input_stage_us", "actions_us", "total_to_flip_return_us"):
        if key in raw[0]:
            stages[key] = distribution([num(r, key) for r in selected])

    top = []
    interval_rows = []
    if active_only:
        for segment in segments:
            for previous, row in zip(segment, segment[1:]):
                new_touch = num(row, "wake_code") == 0 and num(row, "input_events") > 0 \
                    and num(previous, "input_events") == 0
                if not new_touch:
                    interval_rows.append(row)
    else:
        interval_rows = valid[1:]
    for row in sorted(interval_rows, key=lambda r: num(r, "since_present_us"),
                      reverse=True)[:20]:
        top.append({
            "seq": num(row, "seq"),
            "now_ms": num(row, "now_ms"),
            "since_present_us": num(row, "since_present_us"),
            "route": num(row, "route_code", -1),
            "input_events": num(row, "input_events"),
            "animating": num(row, "animating"),
            "draw_us": num(row, "draw_us"),
            "present_us": num(row, "present_us"),
            "poller_us": num(row, "poller_us"),
            "scan_us": num(row, "scan_us"),
        })

    over_period = sum(v > period_us for v in intervals)
    over_33 = sum(v > 33000 for v in intervals)
    over_50 = sum(v > 50000 for v in intervals)
    latency_stats = distribution(latency)
    window_declared = start_ms is not None or end_ms is not None or all_is_interaction
    enough = len(intervals) >= max(1, min_frames - 1)
    frame_pass = enough and over_period == 0 and over_33 == 0 and over_50 == 0
    latency_pass = bool(latency) and latency_stats["p95_us"] <= 32000 \
        and latency_stats["max_us"] <= 50000

    dropped = None
    log_path = csv_path.parent / "player.log"
    if log_path.exists():
        text = log_path.read_text(encoding="utf-8", errors="replace")
        matches = re.findall(r"uxframes exported .*rows=(\d+) dropped_after_cap=(\d+)", text)
        if matches:
            rows, dropped_after = matches[-1]
            match = True
            exported_rows = int(rows)
            dropped_count = int(dropped_after)
        else:
            match = None
        if match:
            dropped = {"exported_rows": exported_rows,
                       "dropped_after_cap": dropped_count}

    return {
        "schema": "r3-uxframes-summary/v1",
        "csv": str(csv_path.resolve()),
        "window": {"start_ms": start_ms, "end_ms": end_ms,
                   "routes": sorted(routes) if routes else "all",
                   "declared_interaction_window": window_declared},
        "rows_in_window": len(valid),
        "selected_interaction_rows": len(selected),
        "episode_count": len(segments) if active_only else None,
        "active_only": active_only,
        "intervals": len(intervals),
        "malformed_or_incomplete_rows": malformed,
        "input_frames": input_frames,
        "animating_frames": anim_frames,
        "period_us": period_us,
        "over_period": over_period,
        "over_33ms": over_33,
        "over_50ms": over_50,
        "interval": distribution(intervals),
        "input_to_flip_return": latency_stats,
        "stages": stages,
        "top_long_frames": top,
        "export": dropped,
        "gates": {
            "min_frames": min_frames,
            "enough_frames": enough,
            "frame_pass": frame_pass,
            "latency_pass": latency_pass,
            "strict_pass": bool(window_declared and frame_pass and latency_pass
                                and (not dropped or dropped["dropped_after_cap"] == 0)),
            "note": "诊断范围不是正式交互窗" if not window_declared else
                    ("CSV环形缓冲发生丢弃" if dropped and dropped["dropped_after_cap"] else ""),
        },
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("csv", type=Path)
    parser.add_argument("--start-ms", type=int)
    parser.add_argument("--end-ms", type=int)
    parser.add_argument("--route", type=int, action="append", default=[])
    parser.add_argument("--min-frames", type=int, default=300)
    parser.add_argument("--period-us", type=int, default=PERIOD_US)
    parser.add_argument("--all-is-interaction", action="store_true")
    parser.add_argument("--active-only", action="store_true",
                        help="只统计 input/animating episode 内的相邻呈现帧")
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()

    result = summarize(args.csv, args.start_ms, args.end_ms, set(args.route),
                       args.min_frames, args.period_us, args.all_is_interaction,
                       args.active_only)
    text = json.dumps(result, ensure_ascii=False, indent=2)
    if args.out:
        args.out.write_text(text + "\n", encoding="utf-8")
    print(json.dumps({k: result[k] for k in (
        "rows_in_window", "intervals", "input_frames", "animating_frames",
        "over_period", "over_33ms", "over_50ms", "interval",
        "input_to_flip_return", "gates", "export")},
        ensure_ascii=False, indent=2))
    if args.out:
        print(f"json={args.out}")


if __name__ == "__main__":
    main()
