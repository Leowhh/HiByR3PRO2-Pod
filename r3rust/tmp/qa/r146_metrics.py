#!/usr/bin/env python3
"""R146 playback / UI regression metrics (standard library only).

Usage:
    python3 r146_metrics.py frames.csv audio.log

Exit codes:
    0  pass
    1  regression found (55 fps flip timeout, failed flip, any audio recover)
    2  insufficient evidence (bad/missing input, invalid encoding/format,
       no valid interval, missing audio evidence, seq break, clock regression,
       missing cell)

Only intervals between adjacent, synchronous flips are measured. An interval
is formed only when both rows belong to the same gesture, the CSV sequence is
contiguous, playing == 1, play_rate == 192000, and gesture_phase is 1..4.
Phase skips inside one gesture are allowed.
"""

import csv
import json
import re
import sys

REQUIRED_COLUMNS = (
    "seq",
    "flip_mono_us",
    "flip_ok",
    "gesture_id",
    "gesture_phase",
    "playing",
    "play_rate",
    "play_pos_frames",
    "route_code",
)
TARGET_PLAYING = 1
TARGET_PLAY_RATE = 192000
VALID_PHASES = (1, 2, 3, 4)
IDLE_OR_CANCEL_PHASES = (0, 5)
LIMIT_NUM = 1000000
FPS_STRICT = 55
FPS_AUX = 60
AUDIO_RECOVER_RE = re.compile(
    r"audio:\s*recover\s+err=(-?\d+)\s+at=([^\s,;]+)", re.IGNORECASE
)
AUDIO_NEGOTIATED_RE = re.compile(
    r"audio:\s*negotiated\s+format=6\s+rate=192000\s+channels=2\b", re.IGNORECASE
)
AUDIO_WRITE_OK_RE = re.compile(r"audio:\s*write\s+ok\b", re.IGNORECASE)

CONFIG = {
    "target_playing": TARGET_PLAYING,
    "target_play_rate": TARGET_PLAY_RATE,
    "valid_gesture_phases": list(VALID_PHASES),
    "idle_or_cancel_phases": list(IDLE_OR_CANCEL_PHASES),
    "timeout_rule": "interval_us * 55 > 1000000 (strict)",
    "timeout_limit_us": round(LIMIT_NUM / FPS_STRICT, 3),
    "fps60_rule": "interval_us * 60 > 1000000 (auxiliary statistics only)",
    "fps60_limit_us": round(LIMIT_NUM / FPS_AUX, 3),
    "audio_evidence_rule": (
        "log must contain 'audio: negotiated format=6 rate=192000 channels=2' "
        "and 'audio: write ok'"
    ),
}

NOTES = [
    "intervals are formed only between adjacent frames of one gesture with "
    "contiguous seq, playing=1, play_rate=192000 and gesture_phase 1..4; "
    "phase skips inside one gesture are allowed",
    "seq gaps, clock regressions, missing cells and missing audio evidence "
    "block a pass (insufficient evidence)",
    "any audio recover line is a failure",
    "the timeout verdict uses interval_us * 55 > 1000000 strictly; 60fps "
    "thresholds are reported as auxiliary statistics and do not change it",
    "audio recover events are counted globally from the log; log lines carry "
    "no frame/gesture identity, so no association is inferred",
]


def parse_int(value):
    if value is None:
        return None
    text = value.strip()
    if not text:
        return None
    try:
        return int(text)
    except ValueError:
        return None


def new_gesture(gesture_id):
    return {
        "gesture_id": gesture_id,
        "frames": 0,
        "segments": 0,
        "intervals": 0,
        "worst_interval_us": None,
        "worst_interval_seq": None,
        "timeouts_55": [],
        "timeouts_60fps": [],
        "failed_flips": [],
        "seq_breaks": [],
        "mono_regressions": [],
        "missing_data": [],
    }


def analyze_frames(path):
    result = {
        "rows_total": 0,
        "blank_lines": 0,
        "valid_frames": 0,
        "excluded_frames": 0,
        "excluded_non_playing": 0,
        "excluded_wrong_play_rate": 0,
        "excluded_idle_or_cancel": 0,
        "excluded_unexpected_phase": 0,
        "excluded_incomplete": 0,
        "missing_columns": [],
        "missing_data": [],
        "gestures": [],
        "overall": None,
        "read_error": None,
    }
    try:
        handle = open(path, "r", encoding="utf-8-sig", newline="")
    except OSError as exc:
        result["read_error"] = "cannot_open_frames_csv: %s" % exc
        return result

    gesture_records = {}
    prev = None
    try:
        with handle:
            reader = csv.reader(handle)
            try:
                header = next(reader)
            except StopIteration:
                result["read_error"] = "empty_frames_csv"
                return result
            column_index = {}
            for pos, name in enumerate(header):
                column_index.setdefault(name.strip(), pos)
            missing_columns = [
                name for name in REQUIRED_COLUMNS if name not in column_index
            ]
            result["missing_columns"] = missing_columns
            if missing_columns:
                return result

            for raw in reader:
                line_no = reader.line_num
                if not raw or all(cell.strip() == "" for cell in raw):
                    result["blank_lines"] += 1
                    continue
                result["rows_total"] += 1

                def cell(name):
                    pos = column_index[name]
                    return raw[pos] if pos < len(raw) else ""

                seq = parse_int(cell("seq"))
                gesture_id = cell("gesture_id").strip()
                phase = parse_int(cell("gesture_phase"))
                playing = parse_int(cell("playing"))
                play_rate = parse_int(cell("play_rate"))
                mono = parse_int(cell("flip_mono_us"))
                flip_ok = parse_int(cell("flip_ok"))

                eligible_shape = (
                    playing == TARGET_PLAYING
                    and phase in VALID_PHASES
                    and bool(gesture_id)
                    and seq is not None
                )
                is_candidate = (
                    eligible_shape
                    and play_rate == TARGET_PLAY_RATE
                    and mono is not None
                    and flip_ok is not None
                )

                missing_fields = []
                if seq is None:
                    missing_fields.append("seq")
                if not gesture_id:
                    missing_fields.append("gesture_id")
                if phase is None:
                    missing_fields.append("gesture_phase")
                if playing is None:
                    missing_fields.append("playing")
                if eligible_shape:
                    if play_rate is None:
                        missing_fields.append("play_rate")
                    if mono is None:
                        missing_fields.append("flip_mono_us")
                    if flip_ok is None:
                        missing_fields.append("flip_ok")
                if missing_fields:
                    result["missing_data"].append(
                        {
                            "line": line_no,
                            "seq": seq,
                            "gesture_id": gesture_id or None,
                            "fields": list(missing_fields),
                        }
                    )
                    if gesture_id:
                        record = gesture_records.get(gesture_id)
                        if record is None:
                            record = new_gesture(gesture_id)
                            gesture_records[gesture_id] = record
                        record["missing_data"].append(
                            {
                                "line": line_no,
                                "seq": seq,
                                "fields": list(missing_fields),
                            }
                        )

                if not is_candidate:
                    if (
                        playing is None
                        or seq is None
                        or not gesture_id
                        or (eligible_shape and play_rate is None)
                    ):
                        result["excluded_incomplete"] += 1
                    elif playing != TARGET_PLAYING:
                        result["excluded_non_playing"] += 1
                    elif play_rate != TARGET_PLAY_RATE:
                        result["excluded_wrong_play_rate"] += 1
                    elif phase in IDLE_OR_CANCEL_PHASES:
                        result["excluded_idle_or_cancel"] += 1
                    elif phase is not None:
                        result["excluded_unexpected_phase"] += 1
                    else:
                        result["excluded_incomplete"] += 1
                    result["excluded_frames"] += 1
                    prev = None
                    continue

                record = gesture_records.get(gesture_id)
                if record is None:
                    record = new_gesture(gesture_id)
                    gesture_records[gesture_id] = record
                record["frames"] += 1
                result["valid_frames"] += 1

                current = {"seq": seq, "mono": mono, "gesture_id": gesture_id}

                # Only flip_ok == 1 is a confirmed synchronous flip.
                if flip_ok != 1:
                    record["failed_flips"].append(seq)
                    prev = None
                    continue

                if prev is None:
                    record["segments"] += 1
                    prev = current
                    continue
                if prev["gesture_id"] != gesture_id:
                    record["segments"] += 1
                    prev = current
                    continue
                if seq != prev["seq"] + 1:
                    record["seq_breaks"].append(
                        {
                            "prev_seq": prev["seq"],
                            "seq": seq,
                            "gap": seq - prev["seq"] - 1,
                        }
                    )
                    record["segments"] += 1
                    prev = current
                    continue

                interval = mono - prev["mono"]
                if interval <= 0:
                    record["mono_regressions"].append(
                        {
                            "prev_seq": prev["seq"],
                            "seq": seq,
                            "prev_mono_us": prev["mono"],
                            "mono_us": mono,
                            "delta_us": interval,
                        }
                    )
                    record["segments"] += 1
                    prev = current
                    continue

                record["intervals"] += 1
                if (
                    record["worst_interval_us"] is None
                    or interval > record["worst_interval_us"]
                ):
                    record["worst_interval_us"] = interval
                    record["worst_interval_seq"] = [prev["seq"], seq]
                timeout_entry = {
                    "seq": [prev["seq"], seq],
                    "interval_us": interval,
                }
                if interval * FPS_STRICT > LIMIT_NUM:
                    record["timeouts_55"].append(dict(timeout_entry))
                if interval * FPS_AUX > LIMIT_NUM:
                    record["timeouts_60fps"].append(dict(timeout_entry))
                prev = current
    except UnicodeDecodeError as exc:
        result["read_error"] = "frames_csv_decode_error: %s" % exc
    except csv.Error as exc:
        result["read_error"] = "frames_csv_parse_error: %s" % exc

    result["gestures"] = list(gesture_records.values())
    return result


def analyze_audio(path):
    result = {
        "lines_total": 0,
        "summary_xruns": 0,
        "recover_total": 0,
        "err_neg32": 0,
        "err_neg32_positions": [],
        "other_errors": [],
        "recover_unparsed": 0,
        "negotiated_format6_192000_stereo": False,
        "negotiated_count": 0,
        "write_ok": False,
        "write_ok_count": 0,
        "evidence_ok": False,
        "empty": False,
        "read_error": None,
        "association": (
            "unavailable: audio log lines carry no frame or gesture identity, "
            "so no per-gesture attribution is produced"
        ),
    }
    try:
        with open(path, "r", encoding="utf-8", errors="strict") as handle:
            text = handle.read()
    except OSError as exc:
        result["read_error"] = "cannot_open_audio_log: %s" % exc
        return result
    except UnicodeDecodeError as exc:
        result["read_error"] = "audio_log_decode_error: %s" % exc
        return result

    if not text.strip():
        result["empty"] = True
        return result

    for line_no, line in enumerate(text.splitlines(), start=1):
        result["lines_total"] += 1
        if AUDIO_NEGOTIATED_RE.search(line):
            result["negotiated_format6_192000_stereo"] = True
            result["negotiated_count"] += 1
        if AUDIO_WRITE_OK_RE.search(line):
            result["write_ok"] = True
            result["write_ok_count"] += 1
        summary = re.search(r"audio:\s*summary\b.*?\bxruns=(\d+)\b", line, re.IGNORECASE)
        if summary:
            result["summary_xruns"] += int(summary.group(1))
        matches = list(AUDIO_RECOVER_RE.finditer(line))
        if not matches:
            if re.search(r"audio:\s*recover\b", line, re.IGNORECASE):
                result["recover_unparsed"] += 1
            continue
        for match in matches:
            err = int(match.group(1))
            at = match.group(2)
            result["recover_total"] += 1
            if err == -32:
                result["err_neg32"] += 1
                result["err_neg32_positions"].append({"line": line_no, "at": at})
            else:
                result["other_errors"].append(
                    {"line": line_no, "err": err, "at": at}
                )

    result["evidence_ok"] = (
        result["negotiated_format6_192000_stereo"] and result["write_ok"]
    )
    return result


def build_overall(records):
    worst = None
    worst_seq = None
    worst_gid = None
    for record in records:
        value = record["worst_interval_us"]
        if value is not None and (worst is None or value > worst):
            worst = value
            worst_seq = record["worst_interval_seq"]
            worst_gid = record["gesture_id"]

    def flatten(key):
        items = []
        for record in records:
            for item in record[key]:
                entry = dict(item)
                entry["gesture_id"] = record["gesture_id"]
                items.append(entry)
        return items

    failed = [
        {"gesture_id": record["gesture_id"], "seq": seq}
        for record in records
        for seq in record["failed_flips"]
    ]
    return {
        "gesture_count": len(records),
        "frames": sum(record["frames"] for record in records),
        "intervals": sum(record["intervals"] for record in records),
        "worst_interval_us": worst,
        "worst_interval_seq": worst_seq,
        "worst_interval_gesture_id": worst_gid,
        "timeout_count_55": sum(len(record["timeouts_55"]) for record in records),
        "timeouts_55": flatten("timeouts_55"),
        "timeouts_60fps": flatten("timeouts_60fps"),
        "failed_flip_count": len(failed),
        "failed_flips": failed,
        "seq_breaks": flatten("seq_breaks"),
        "mono_regressions": flatten("mono_regressions"),
        "missing_data": [],
    }


def build_report(frames_path, audio_path):
    frames = analyze_frames(frames_path)
    audio = analyze_audio(audio_path)
    overall = build_overall(frames["gestures"])
    overall["missing_data"] = frames["missing_data"]
    frames["overall"] = overall

    insufficient = []
    if frames["read_error"]:
        insufficient.append(frames["read_error"])
    if frames["missing_columns"]:
        insufficient.append(
            "missing_required_columns: " + ",".join(frames["missing_columns"])
        )
    if frames["rows_total"] == 0 and not frames["read_error"]:
        insufficient.append("no_data_rows")
    if frames["valid_frames"] == 0:
        insufficient.append("no_valid_playback_frames")
    if overall["intervals"] == 0:
        insufficient.append("no_valid_sync_flip_intervals")
    if frames["missing_data"]:
        insufficient.append(
            "missing_cell_values: %d row(s)" % len(frames["missing_data"])
        )
    if overall["seq_breaks"]:
        insufficient.append(
            "sequence_break: %d" % len(overall["seq_breaks"])
        )
    if overall["mono_regressions"]:
        insufficient.append(
            "clock_regression: %d" % len(overall["mono_regressions"])
        )
    if audio["read_error"]:
        insufficient.append(audio["read_error"])
    if audio["empty"]:
        insufficient.append("audio_log_empty")
    if not audio["read_error"] and not audio["evidence_ok"]:
        insufficient.append("audio_evidence_missing")

    recover_events = audio["recover_total"] + audio["recover_unparsed"]
    fail = []
    if overall["timeout_count_55"]:
        fail.append("sync_flip_timeout_55: %d" % overall["timeout_count_55"])
    if overall["failed_flip_count"]:
        fail.append("failed_flip: %d" % overall["failed_flip_count"])
    if recover_events:
        fail.append("audio_recover: %d" % recover_events)

    # The summary is optional for older builds. A damaged log can still
    # retain a nonzero XRUN count even when individual recovery lines are lost.
    if audio["summary_xruns"] > audio["err_neg32"]:
        fail.append("audio_xruns_in_summary: %d" % audio["summary_xruns"])

    if insufficient:
        status = "insufficient_evidence"
        exit_code = 2
    elif fail:
        status = "fail"
        exit_code = 1
    else:
        status = "pass"
        exit_code = 0

    error = None
    if frames["read_error"]:
        error = frames["read_error"]
    elif frames["missing_columns"]:
        error = "missing_required_columns: " + ",".join(frames["missing_columns"])
    elif audio["read_error"]:
        error = audio["read_error"]

    notes = list(NOTES)
    if overall["timeouts_60fps"]:
        notes.append(
            "60fps auxiliary: %d interval(s) exceed 1000000/60 us"
            % len(overall["timeouts_60fps"])
        )

    return {
        "tool": "r146_metrics",
        "version": 2,
        "inputs": {"frames_csv": frames_path, "audio_log": audio_path},
        "config": CONFIG,
        "frames": frames,
        "audio": audio,
        "status": status,
        "exit_code": exit_code,
        "error": error,
        "fail_reasons": fail,
        "insufficient_reasons": insufficient,
        "notes": notes,
    }


def _print_json(payload):
    print(json.dumps(payload, ensure_ascii=False, indent=2))


def main(argv):
    if len(argv) != 3:
        _print_json(
            {
                "tool": "r146_metrics",
                "version": 2,
                "status": "insufficient_evidence",
                "exit_code": 2,
                "error": "usage: python3 r146_metrics.py frames.csv audio.log",
                "insufficient_reasons": ["bad_arguments"],
            }
        )
        return 2
    try:
        report = build_report(argv[1], argv[2])
    except Exception as exc:  # invalid input must still yield JSON
        _print_json(
            {
                "tool": "r146_metrics",
                "version": 2,
                "status": "insufficient_evidence",
                "exit_code": 2,
                "inputs": {"frames_csv": argv[1], "audio_log": argv[2]},
                "error": "%s: %s" % (type(exc).__name__, exc),
                "insufficient_reasons": ["input_error"],
            }
        )
        return 2
    _print_json(report)
    return report["exit_code"]


if __name__ == "__main__":
    sys.exit(main(sys.argv))
