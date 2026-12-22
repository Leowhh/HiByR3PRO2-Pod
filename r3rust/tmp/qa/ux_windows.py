#!/usr/bin/env python3
"""Interaction-window statistics for the extended R3 UX CSV.

A window starts at the first present after a DOWN and ends at the last present
of the contiguous touch/fling segment. Idle gaps before DOWN and after the
final animation frame are excluded. This is intentionally stricter than
--active-only and does not hide individual long intervals.
"""
import argparse
import csv
import json
import statistics
from pathlib import Path

PERIOD_US = 1_000_000 // 60


def pct(values, p):
    if not values:
        return None
    values = sorted(values)
    return values[min(len(values) - 1, int((len(values) - 1) * p / 100))]


def stats(values):
    return {
        "n": len(values),
        "p50_us": pct(values, 50),
        "p95_us": pct(values, 95),
        "p99_us": pct(values, 99),
        "max_us": max(values) if values else None,
        "mean_us": round(sum(values) / len(values), 1) if values else None,
    }


def analyze(rows, period=PERIOD_US):
    by_g = {}
    for r in rows:
        by_g.setdefault(int(r["gesture_id"]), []).append(r)
    windows = []
    for gid, rs in sorted(by_g.items()):
        if gid == 0 or not any(int(r["gesture_phase"]) in (1, 2, 3) for r in rs):
            continue
        # Exclude idle records carrying the previous gesture id after fling end.
        active = [r for r in rs if int(r["gesture_phase"]) != 0]
        if not active:
            continue
        first_seq = int(active[0]["seq"])
        last_seq = int(active[-1]["seq"])
        segment = [r for r in rs if first_seq <= int(r["seq"]) <= last_seq]
        windows.append((gid, segment))
    intervals, latencies, draws, present = [], [], [], []
    over_period = over_33 = over_50 = 0
    per_gesture = []
    for gid, rs in windows:
        iv = [int(r["since_present_us"]) for r in rs[1:]]
        # The first row's gap spans idle before DOWN, not the interaction.
        lat = [int(r["input_to_flip_return_us"]) for r in rs
               if int(r["input_to_flip_return_us"]) >= 0]
        du = [int(r["draw_us"]) for r in rs]
        pr = [int(r["present_us"]) for r in rs]
        intervals.extend(iv)
        latencies.extend(lat)
        draws.extend(du)
        present.extend(pr)
        over_period += sum(x > period for x in iv)
        over_33 += sum(x > 33000 for x in iv)
        over_50 += sum(x > 50000 for x in iv)
        per_gesture.append({
            "gesture_id": gid,
            "frames": len(rs),
            "first_seq": int(rs[0]["seq"]),
            "last_seq": int(rs[-1]["seq"]),
            "drag_frames": sum(int(r["gesture_phase"]) in (1, 2, 3) for r in rs),
            "fling_frames": sum(int(r["gesture_phase"]) == 4 for r in rs),
            "interval": stats(iv),
            "input_to_flip": stats(lat),
            "draw": stats(du),
            "present": stats(pr),
            "over_period": sum(x > period for x in iv),
            "over_33ms": sum(x > 33000 for x in iv),
            "over_50ms": sum(x > 50000 for x in iv),
            "max_sync_us": max(int(r["lib_sync_us"]) for r in rs),
            "max_chrome_us": max(int(r["lib_chrome_us"]) for r in rs),
            "max_list_us": max(int(r["lib_list_us"]) for r in rs),
        })
    return {
        "period_us": period,
        "window_semantics": "first post-DOWN present through last non-idle touch/fling row; first pre-DOWN gap excluded",
        "gesture_count": len(windows),
        "frames": sum(len(rs) for _, rs in windows),
        "intervals": stats(intervals),
        "input_to_flip_return": stats(latencies),
        "draw": stats(draws),
        "present": stats(present),
        "over_period": over_period,
        "over_33ms": over_33,
        "over_50ms": over_50,
        "strict_frame_pass": None,
        "strict_latency_pass": None,
        "diagnostic_only": True,
        "frame_thresholds_only": len(intervals) >= 300 and over_period == 0,
        "latency_thresholds_only": bool(latencies) and pct(latencies, 95) <= 32000 and max(latencies) <= 50000,
        "per_gesture": per_gesture,
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("csv")
    ap.add_argument("--out")
    ap.add_argument("--period-us", type=int, default=PERIOD_US)
    args = ap.parse_args()
    with open(args.csv, newline="", encoding="utf-8") as f:
        rows = list(csv.DictReader(f))
    result = analyze(rows, args.period_us)
    text = json.dumps(result, ensure_ascii=False, indent=2)
    if args.out:
        Path(args.out).write_text(text + "\n", encoding="utf-8")
    print(json.dumps({k: v for k, v in result.items() if k != "per_gesture"}, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
