#!/usr/bin/env python3
"""Summarize R3 QA invoke.ps1 runs without mixing timestamps and durations.

Only Python's standard library is used. Invalid runs are never dropped silently:
the caller passes the explicit valid run list and every run identity is checked.
"""

from __future__ import annotations

import argparse
import csv
import json
import re
import statistics
import sys
from pathlib import Path

FRAME_RE = re.compile(r"^frame \d+ t=(\d+)ms dur (\d+)ms", re.M)
ERROR_RE = re.compile(r"panic|underrun|out of memory", re.I)


def percentile(values: list[float], fraction: float) -> float:
    if not values:
        raise ValueError("empty sample")
    ordered = sorted(values)
    position = (len(ordered) - 1) * fraction
    low = int(position)
    high = min(low + 1, len(ordered) - 1)
    return ordered[low] + (ordered[high] - ordered[low]) * (position - low)


def read_int(row: dict[str, str], key: str) -> int | None:
    try:
        return int(row[key])
    except (KeyError, TypeError, ValueError):
        return None


def summarize_run(
    run_dir: Path,
    expected_md5: str | None,
    expected_query: str | None,
    require_audio: bool,
    min_frames: int = 0,
) -> dict:
    log_path = run_dir / "player.log"
    log = log_path.read_text(encoding="utf-8", errors="replace")
    durations = [int(match.group(2)) for match in FRAME_RE.finditer(log)]
    if not durations:
        raise ValueError(f"{run_dir.name}: no frame durations in player.log")
    if len(durations) < min_frames:
        raise ValueError(f"{run_dir.name}: only {len(durations)} frames, need {min_frames}")

    identity_path = run_dir / "identity.txt"
    identity = identity_path.read_text(encoding="utf-8", errors="replace") if identity_path.exists() else ""
    if expected_md5 and expected_md5.lower() not in identity.lower():
        raise ValueError(f"{run_dir.name}: identity.txt lacks expected MD5 {expected_md5}")

    state_path = run_dir / "state.txt"
    state = state_path.read_text(encoding="utf-8", errors="replace") if state_path.exists() else ""
    query = next((line[3:] for line in state.splitlines() if line.startswith("sh=")), None)
    if expected_query is not None and query != expected_query:
        raise ValueError(f"{run_dir.name}: expected query {expected_query!r}, found {query!r}")

    audio_starts = len(re.findall(r"audio: start rc=0", log))
    if require_audio and audio_starts < 1:
        raise ValueError(f"{run_dir.name}: no successful audio start")

    rss: list[int] = []
    vmdata: list[int] = []
    memavail: list[int] = []
    with (run_dir / "memory.csv").open(encoding="utf-8-sig", errors="replace", newline="") as handle:
        for row in csv.DictReader(handle):
            if row.get("uptime_s") == "gone":
                continue
            value = read_int(row, "rss_kb")
            if value is not None:
                rss.append(value)
            value = read_int(row, "vmdata_kb")
            if value is not None:
                vmdata.append(value)
            value = read_int(row, "memavail_kb")
            if value is not None:
                memavail.append(value)
    if not rss or not vmdata or not memavail:
        raise ValueError(f"{run_dir.name}: incomplete memory.csv")

    errors = len(ERROR_RE.findall(log))
    return {
        "run": run_dir.name,
        "frames": len(durations),
        "draw_median_ms": percentile(durations, 0.50),
        "draw_p95_ms": percentile(durations, 0.95),
        "draw_max_ms": max(durations),
        "rss_peak_kb": max(rss),
        "vmdata_peak_kb": max(vmdata),
        "memavail_min_kb": min(memavail),
        "audio_starts": audio_starts,
        "error_lines": errors,
        "query": query,
    }


def summarize_group(rows: list[dict]) -> dict:
    keys = [
        "draw_median_ms",
        "draw_p95_ms",
        "draw_max_ms",
        "rss_peak_kb",
        "vmdata_peak_kb",
        "memavail_min_kb",
    ]
    return {key: statistics.median(row[key] for row in rows) for key in keys}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runs-root", type=Path, required=True)
    parser.add_argument("--baseline", nargs="+", required=True, help="valid baseline run names")
    parser.add_argument("--candidate", nargs="+", required=True, help="valid candidate run names")
    parser.add_argument("--baseline-md5")
    parser.add_argument("--candidate-md5")
    parser.add_argument("--expected-query", help="require state.txt sh=VALUE for every run")
    parser.add_argument("--baseline-expected-query", help="override query requirement for baseline")
    parser.add_argument("--candidate-expected-query", help="override query requirement for candidate")
    parser.add_argument("--baseline-no-query", action="store_true", help="do not require sh= for baseline")
    parser.add_argument("--candidate-no-query", action="store_true", help="do not require sh= for candidate")
    parser.add_argument("--min-frames", type=int, default=0, help="reject incomplete short rounds")
    parser.add_argument("--require-audio", action="store_true")
    parser.add_argument("--output", type=Path, help="optional JSON output path")
    args = parser.parse_args()

    if len(args.baseline) < 3 or len(args.candidate) < 3:
        parser.error("at least three valid runs per version are required")

    groups: dict[str, list[dict]] = {}
    for label, names, md5 in [
        ("baseline", args.baseline, args.baseline_md5),
        ("candidate", args.candidate, args.candidate_md5),
    ]:
        query = args.expected_query
        override = getattr(args, f"{label}_expected_query")
        if override is not None:
            query = override
        if getattr(args, f"{label}_no_query"):
            query = None
        groups[label] = [
            summarize_run(
                args.runs_root / name,
                md5,
                query,
                args.require_audio,
                args.min_frames,
            )
            for name in names
        ]

    summary = {label: summarize_group(rows) for label, rows in groups.items()}
    change_pct = {
        key: (summary["candidate"][key] / summary["baseline"][key] - 1.0) * 100.0
        for key in summary["baseline"]
        if summary["baseline"][key] != 0
    }
    result = {
        "schema": "r3-ac5-summary/v1",
        "metric_rules": {
            "frame": "player.log frame dur (second capture group), all routes",
            "p95": "linear interpolation at (n-1)*0.95 within each run",
            "aggregate": "median of per-run values across valid rounds",
            "memory": "per-run RSS/VmData peak and MemAvailable minimum, then median across rounds",
        },
        "runs": groups,
        "median_of_rounds": summary,
        "candidate_change_pct": change_pct,
    }
    text = json.dumps(result, ensure_ascii=False, indent=2)
    if args.output:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(text + "\n", encoding="utf-8")
    print(text)
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, ValueError) as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        raise SystemExit(2)
