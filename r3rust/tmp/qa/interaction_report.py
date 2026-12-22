#!/usr/bin/env python3
"""Offline, fail-closed, single-run analysis. Never certifies a device or a build."""
import argparse
import csv
import itertools
import json
import re
from pathlib import Path
from uxframes_summary import distribution, PERIOD_US, TARGET_FPS, PANEL_US

SCROLL = {"songs", "albums", "search", "input100"}
CONFIG = {
    "library.txt": "fa1e60a1d5f2e282470cc85c571823c9",
    "state.txt": "d1292429e201a85ba07abca5fff815a9",
    "ui.conf": "3d6e4eaf805cf9c2ca3ef8083a05f547",
    "eq.conf": "3208c56a9e7eb534823dcf0c628e4e7b",
    "home.conf": "b36c8f487a1c6b81eb066c7c6db616f7",
}
PUBLISH = {"grid", "publish", "detail", "library", "clear_query", "songs_tab"}
SEARCH = ["keyboard", "english", "d", "z", "q", "publish"]
PLANS = {
    "songs": ["library"] + ["songs"] * 18,
    "albums": ["library", "grid"] + ["albums"] * 18,
    "search": ["library"] + SEARCH + ["search"] * 18,
    "transition": ["library", "grid", "detail", "back_detail", "songs_tab", "play", "seek", "back_player", "home"],
    "stress": ["library", "songs", "grid", "albums", "songs_tab"] + SEARCH + ["search", "clear_query", "home"],
    "input100": ["library", "input100"],
}
REQUIRED = set("seq flip_mono_us gesture_id gesture_phase draw_us present_us input_events "
               "input_to_flip_return_us event_time_valid route_code animating".split())
EXTENDED = set("lib_tab scroll_px max_scroll_px search_pending search_generation query_dzq "
               "group_pending keyboard scoped view_count flip_ok pan_start_us touch_x touch_y "
               "input_still_readable read_cap_hits art_pending first_event_mono_us gesture_moves "
               "playing play_pos_frames play_rate".split())


def read(path):
    return path.read_text(encoding="utf-8-sig", errors="replace") if path.is_file() else ""


def pairs(rows):
    return zip(rows, rows[1:])


def timings(groups):
    rows = list(itertools.chain.from_iterable(groups))
    samples = [(b["flip_mono_us"] - a["flip_mono_us"], b)
               for g in groups for a, b in pairs(g)]
    intervals = [v for v, _ in samples]
    # Supplemental one-second spans must never bridge two separate actions.
    spans = [b["flip_mono_us"]-a["flip_mono_us"] for g in groups
             for a,b in zip(g,g[TARGET_FPS:])]
    inputs = [r for r in rows if r["input_events"] > 0]
    latency = [r["input_to_flip_return_us"] for r in inputs
               if r["event_time_valid"] == 1 and r["input_to_flip_return_us"] >= 0]
    return dict(frames=len(rows), interval=distribution(intervals),
                over_16129=sum(t > PANEL_US for t in intervals),
                over_16234=sum(t > 16234 for t in intervals),
                over_16666=sum(t * TARGET_FPS > 1_000_000 for t in intervals),
                continuous_60_intervals=dict(n=len(spans),over_one_second=sum(v>1_000_000 for v in spans),
                                             max_us=max(spans,default=None)),
                over_33000=sum(t > 33000 for t in intervals),
                over_50000=sum(t > 50000 for t in intervals),
                input_to_flip=distribution(latency), invalid_inputs=len(inputs)-len(latency),
                draw=distribution([r["draw_us"] for r in rows]),
                present=distribution([r["present_us"] for r in rows]),
                top20=[dict(r, interval_us=t, draw_wall_minus_cpu_us=r["draw_us"]-r["draw_cpu_us"]
                            if "draw_cpu_us" in r else None)
                       for t, r in sorted(samples, key=lambda item: -item[0])[:20]])


def seek_errors(log, expected):
    """Require independent ack within one MP3 frame and two subsequent advances."""
    errors = []
    events = re.findall(r"qa_seek (\w+) id=(\d+)([^\n]*)", log)
    if "audio: start rc=0" not in log or len(events) != expected * 4:
        errors.append("audio start or seek event count mismatch")
    for i in range(expected):
        group = events[i*4:i*4+4]
        if [(op, int(n)) for op, n, _ in group] != [(op, i+1) for op in ("request","ack","advance","advance")]:
            errors.append(f"seek {i+1}: missing, duplicate, timeout or reordered")
            continue
        req, ack, first, second = [dict((k, int(v)) for k, v in re.findall(r"(\w+)=(\d+)", line))
                                   for _, _, line in group]
        if (ack["rate"] <= 0 or ack["ms"] > 1500 or abs(ack["pos"]-req["target"]) > 1152
                or not ack["pos"] < first["pos"] < second["pos"]):
            errors.append(f"seek {i+1}: wrong position or no forward progress")
    return errors


def memory(path):
    data = list(csv.DictReader(read(path).splitlines()))
    if [int(d["round"]) for d in data] != list(range(1, 21)):
        raise ValueError("expected 20 ordered stress samples")
    result = {}
    for key in ("rss_kb", "hwm_kb", "vmdata_kb", "threads"):
        v = [int(d[key]) for d in data]
        if min(v) <= 0:
            raise ValueError("invalid resource sample")
        tail = v[-10:]
        result[key] = dict(samples=v, last10_range=max(tail)-min(tail),
                           last10_slope_per_round=sum((i-4.5)*x for i,x in enumerate(tail))/82.5)
    return result


def advances(rows):
    # Post-UP progress rows are evidence for playback only, outside timing windows.
    return sum(a["playing"] == b["playing"] == 1 and a["play_rate"] == b["play_rate"] > 0
               and a["play_pos_frames"] < b["play_pos_frames"] for a,b in pairs(rows))


def window(name, rows, extended):
    # Retain the last animation frame and the first published view, even after
    # a long wait. Never classify a gap by its duration.
    last = max((i for i,r in enumerate(rows) if r["input_events"] or r["gesture_phase"]
                or r["animating"]), default=0)
    ready = None
    if extended and name in PUBLISH:
        for i, r in enumerate(rows):
            if r["route_code"] != 1 or r["keyboard"] or r["search_pending"] or r["group_pending"]:
                continue
            if r["lib_tab"] != int(name == "grid") or r["scoped"] != int(name == "detail"): continue
            if r["query_dzq"] != int(name == "publish"): continue
            count = {"grid":224, "publish":12}.get(name, 5015)
            if r["view_count"] <= 0 or (name != "detail" and r["view_count"] != count): continue
            ready = r["seq"]
            last = max(last, i)
            break
    return rows[:last+1], ready


def inspect_run(root):
    errors = []
    trace = read(root/"touch-events.log")
    log = read(root/"player.log")
    console = read(root/"run-console.txt")
    identity = read(root/"identity.txt")
    scene_match = re.search(r"^SCENE (\w+)$", trace, re.M)
    scene = scene_match[1] if scene_match else "legacy"
    result = dict(run=root.name, scene=scene, errors=errors, status="diagnostic",
                  metric="evdev to FBIOPAN_DISPLAY return, not scanout",
                  target_fps=TARGET_FPS, max_whole_us=PERIOD_US,
                  theory_us=PANEL_US, historical_panel_reference_us=16234)
    if not (root/"uxframes.csv").is_file():
        errors.append("no UX CSV; baseline measurement capabilities may differ")
        return result
    reader = csv.DictReader(read(root/"uxframes.csv").splitlines())
    fields = set(reader.fieldnames or [])
    if not REQUIRED <= fields or len(fields) != len(reader.fieldnames):
        raise ValueError("missing or duplicate columns")
    rows = [{k:int(v) for k,v in r.items()} for r in reader]
    if not rows or any(b["seq"] != a["seq"]+1 or b["flip_mono_us"] <= a["flip_mono_us"]
                       or b["gesture_id"] < a["gesture_id"] for a,b in pairs(rows)):
        raise ValueError("empty, missing or unordered frames")
    result["all_frames"] = timings([rows])
    extended = EXTENDED <= fields
    from functional_report import EXPECTED as CHECKS
    if not extended or (scene not in PLANS and scene not in CHECKS):
        errors.append("no labelled r95 trace and/or route, scroll, flip state")
    exports = re.findall(r"uxframes exported .*rows=(\d+) dropped_after_cap=(\d+)", log)
    if not exports or exports[-1] != (str(len(rows)), "0") or rows[0]["seq"] != 0:
        errors.append("missing, truncated or overwritten export")
    if "QA_RUN_DONE" not in console.splitlines() or "TOUCH_DONE" not in trace.splitlines() or "QA_ERROR" in console:
        errors.append("missing normal completion")
    if re.search(r"panic|underrun|out of memory|writer unavailable|write failed", log, re.I):
        errors.append("runtime error")
    meta = json.loads(read(root/"run.json") or "{}")
    md5 = meta.get("ExpectedMd5","")
    env = read(root/"qa.env")
    exe = meta.get("Exe", "/usr/data/r3dev/r3player")
    pid = str(meta.get("Running",""))
    if (meta.get("TimedOut") is not False or not re.fullmatch("[0-9a-f]{32}",md5)
            or not pid.isdigit() or f"instances=1 pids={pid}" not in console.splitlines()
            or f"pid={pid}\n" not in identity or f"md5={md5} " not in identity
            or not re.fullmatch(r"/usr/data/r3dev/(?:qa/r[0-9]{2,3}/)?r3player", exe)
            or f"exe={exe}" not in identity.splitlines()
            or (exe != "/usr/data/r3dev/r3player" and f"R3_BIN={exe}" not in env.split())):
        errors.append("unverified PID/exe/MD5 or timeout")
    result["md5"] = md5
    result["configs"] = dict((k,v) for v,k in re.findall(r"([a-f0-9]{32})\s+/usr/data/r3dev/([\w.]+)",console))
    expected_config = CONFIG.copy()
    if "R3_STATE_SRC=/tmp/r3qa95/state-zero.txt" in env.split():
        # Exact same state as the original fixture with only vol=5 changed to vol=0.
        expected_config["state.txt"] = "60b91f7fbc4274ddfac489df6c1a3ce5"
    if scene == "cue" and "R3_STATE_SRC=/tmp/r3qa95/cue-state.txt" in env.split():
        expected_config["state.txt"] = "44f4ed1b5eab5f1747613c49f34d1541"
    if result["configs"] != expected_config:
        errors.append("unverified config or stable library")
    if extended and any(r["flip_ok"] != 1 or min(r["draw_us"], r["present_us"], r["input_events"]) < 0
                        or r["pan_start_us"] <= 0 or r["flip_mono_us"]-r["pan_start_us"] != r["present_us"]
                        or (r["input_events"] and (r["event_time_valid"] != 1
                            or not 0 < r["first_event_mono_us"] <= r["flip_mono_us"]
                            or r["flip_mono_us"]-r["first_event_mono_us"] != r["input_to_flip_return_us"]))
                        for r in rows):
        errors.append("invalid timestamps or failed pan")
    actions = [line.split() for line in trace.splitlines() if line.startswith("ACTION ")]
    if scene in CHECKS and extended:
        from functional_report import check_run
        if meta.get("FunctionalCheck") != scene or f"R3_QA_CHECK={scene}" not in env.split():
            errors.append("functional scene mismatch")
        if scene == "cue":
            errors.extend(seek_errors(log, 5))
        return check_run(root,result,rows,trace,log)
    rounds = 20 if scene == "stress" else 5 if scene == "transition" else 1
    plan = PLANS.get(scene, [])
    if "EXTENDED_V3" in trace.splitlines():
        if "R3_QA_EXTENDED=1" not in env.split(): errors.append("unexpected extended trace")
        if scene in ("songs","albums","search"): plan = plan + [scene]*10
        elif scene!="transition": errors.append("bad extended scene")
    elif "R3_QA_EXTENDED=1" in env.split():
        errors.append("extended trace missing")
    if scene == "transition" and "TRANSITION_V2" not in trace.splitlines():
        plan = [name for name in plan if name != "songs_tab"]
    expected = [(0, "unlock")] + [(i, name) for i in range(1, rounds+1) for name in plan]
    if (any(len(a) != 11 for a in actions) or [(int(a[2]), a[3]) for a in actions] != expected
            or [int(a[1]) for a in actions] != list(range(1,len(actions)+1))
            or re.findall(r"ROUND_DONE=(\d+)",trace) != [str(i) for i in range(1,rounds+1)]):
        errors.append("wrong action order or missing rounds")
    groups = {n:list(g) for n,g in itertools.groupby(rows, key=lambda r:r["gesture_id"]) if n}
    if list(groups) != list(range(1,len(actions)+1)):
        errors.append("gesture IDs do not match trace")
    down = re.findall(r"^EVINJ down (\d+) (.+)$",trace,re.M)
    up = re.findall(r"^EVINJ up (\d+) (\d+)$",trace,re.M)
    if len(down) != len(actions) or len(up) != len(actions):
        errors.append("missing injector timestamps")
    segments, selected, phases = [], [], {}
    moving = 0
    for gid, group in groups.items():
        a = actions[gid-1] if gid <= len(actions) else None
        name = a[3] if a else "unlabelled"
        active, ready = window(name, group, extended)
        first, last = active[0], active[-1]
        segment = dict(interaction_id=gid, action=name, round=int(a[2]) if a else None,
                       start_us=first["flip_mono_us"], end_us=last["flip_mono_us"],
                       first_seq=first["seq"], last_seq=last["seq"], frames=len(active),
                       idle_frames_after=len(group)-len(active), first_ready_seq=ready,
                       routes=sorted(set(r["route_code"] for r in active)))
        if extended and a:
            releases = [r for r in active if r["gesture_phase"] == 3]
            if (not first["input_events"] or len(releases) != 1 or not releases[0]["input_events"]
                    or (releases[0]["touch_x"],releases[0]["touch_y"]) != (int(a[6]),int(a[7]))
                    or any(r["gesture_phase"] == 5 for r in active)):
                errors.append(f"{gid}: missing, duplicate or wrong UP")
            segment["moves"] = last["gesture_moves"]
            if "EXTENDED_V3" in trace.splitlines() and name in ("songs","albums","search","seek"):
                expected_motion = ["3600","180","80"] if name=="seek" else ["420","24","40"]
                if a[8:]!=expected_motion or last["gesture_moves"]!=int(expected_motion[1]):
                    errors.append(f"{gid}: unexpected extended drag length")
            if name == "input100" and (a[8:] != ["1700","100","40"] or last["gesture_moves"] != 100):
                errors.append(f"{gid}: expected 100 moves")
            if gid <= min(len(down),len(up)):
                start, coords = down[gid-1]
                end, ref = up[gid-1]
                if (ref != start or int(start) >= int(end) or coords.split() != a[4:9]
                        or (gid > 1 and int(start) <= int(up[gid-2][0]))
                        or not int(start) <= segment["start_us"] <= segment["end_us"]
                        or int(end) > segment["end_us"]+50000
                        or (releases and releases[0]["flip_mono_us"] < int(end)-50000)):
                    errors.append(f"{gid}: mismatched injector trace")
                segment.update(injected_down_us=int(start), injected_up_us=int(end))
                if ready is not None:
                    published = active[ready-first["seq"]]
                    segment["ready_from_down_us"] = published["flip_mono_us"] - int(start)
                    segment["generation"] = published["search_generation"]
            if name in PUBLISH and ready is None:
                errors.append(f"{gid}: expected view never published")
            if name in SEARCH[:-1] and not last["keyboard"]:
                errors.append(f"{gid}: expected keyboard")
            if name in ("home","play","back_player","seek","back_detail"):
                target = {"home":0, "play":2, "back_player":1, "seek":2, "back_detail":1}[name]
                if last["route_code"] != target or (name == "back_detail" and last["scoped"] != 0):
                    errors.append(f"{gid}: wrong destination")
            if name == "seek" and releases:
                segment["post_seek_advances"] = advances(group[group.index(releases[0])+1:])
                if segment["post_seek_advances"] < 2:
                    errors.append(f"{gid}: no sustained playback after seek")
            if name in SCROLL:
                if any(r["route_code"] != 1 or r["lib_tab"] != int(name=="albums")
                       or r["query_dzq"] != int(name=="search") or r["keyboard"] or r["scoped"]
                       or r["search_pending"] or r["group_pending"] or r["max_scroll_px"] <= 0
                       or r["view_count"] != {"search":12, "albums":224}.get(name, 5015) for r in active):
                    errors.append(f"{gid}: wrong scroll view")
                pos = [max(0,min(r["scroll_px"],r["max_scroll_px"])) for r in active]
                delta = [abs(b-a) for a,b in pairs(pos)]
                segment.update(distance_px=sum(delta), moving_frames=sum(d>0 for d in delta),
                               reached_end=any(r["scroll_px"] >= r["max_scroll_px"] for r in active),
                               rubber_frames=sum(r["scroll_px"] != x for r,x in zip(active,pos)),
                               stationary_intervals=delta.count(0), result_count=last["view_count"])
                moving += segment["moving_frames"]
                if not sum(delta): errors.append(f"{gid}: no effective movement")
        segments.append(segment)
        if name != "unlock" and (scene == "transition" or name != "library"):
            selected.append(active)
            if extended:
                phase = "typing" if name in SEARCH[:-1] else name
                phases.setdefault(phase, []).append(active)
    result["segments"] = segments
    result["moving_frames"] = moving if extended else None
    stats = result["interaction"] = timings(selected)
    result["phases"] = {name:timings(groups) for name,groups in phases.items()}
    if not selected or stats["invalid_inputs"] or not stats["input_to_flip"]["n"]:
        errors.append("missing valid input latency")
    if extended:
        result["queue"] = dict(read_cap_hits=sum(r["read_cap_hits"] for r in rows),
                               unread_frames=sum(r["input_still_readable"] > 0 for r in rows),
                               max_art_pending=max(r["art_pending"] for r in rows))
        if any(r["read_cap_hits"] or r["input_still_readable"] or r["art_pending"] > 6 for r in rows):
            errors.append("input queue or cover backlog requires review")
    if scene in ("search","stress") and not re.search(r"^sh=dzq$",read(root/"state.txt"),re.M):
        errors.append("missing saved query")
    if scene == "stress" and extended:
        result["memory"] = mem = memory(root/"stress-memory.csv")
        if any(r["route_code"] == 2 for r in rows) or mem["rss_kb"]["last10_range"] > 512 or mem["threads"]["last10_range"] > 1:
            errors.append("unexpected player or resource range exceeded")
        result["queue_by_round"] = []
        for i in range(1,21):
            samples = [r for s in segments if s["round"] == i for r in groups[s["interaction_id"]]]
            result["queue_by_round"].append(dict(round=i,
                unread_frames=sum(r["input_still_readable"] > 0 for r in samples),
                read_cap_hits=sum(r["read_cap_hits"] for r in samples),
                last_art_pending=next((r["art_pending"] for r in reversed(samples) if r["art_pending"] >= 0), None)))
    if scene == "transition" and "audio: start rc=0" not in log:
        errors.append("missing audio start")
    if extended:
        result["mode"] = "legacy" if "R3_UX_LEGACY=1" in env.split() else "candidate"
    if extended and (f"R3_SCENE={scene}" not in env.split() or "R3_UXPROBE=1" not in env.split()):
        errors.append("missing probe or scene declaration")
    if "R3_UX_TASKS=" in env:
        counts = re.findall(r"^uxtasks exported rows=(\d+) dropped=(\d+)$", log, re.M)
        if len(counts)!=1 or not (root/"uxtasks.csv").is_file():
            errors.append("missing task export")
        else:
            data = list(csv.DictReader(read(root/"uxtasks.csv").splitlines()))
            if not data or len(data)!=int(counts[0][0]):
                errors.append("task CSV truncated")
            result["tasks"] = dict(records=len(data),dropped=int(counts[0][1]))
        if not errors: result["status"]="diagnostic_only"
    elif scene == "transition" and "R3_QA_SEEK=1" in env.split():
        errors.extend(seek_errors(log, rounds))
        if not errors: result["status"] = "functional_checks_only"
    elif scene in ("songs","albums","search","transition"):
        if re.search(r"R3_(DUMP|ALLOC_LOG|MEMPROF|LIBPROF|PROF_VERBOSE|UX_STALL|UXINPUT|QA_SEEK|TRACE|INPUTDBG|TOUCH_LOG)=", env):
            errors.append("functional or verbose diagnostics enabled")
        if (moving if scene in SCROLL else stats["frames"]) < 300:
            errors.append("fewer than 300 effective frames")
        if not errors:
            latency = stats["input_to_flip"]
            result["status"] = ("thresholds_missed" if stats["over_16666"] or latency["p95_us"] > 32000
                                or latency["max_us"] > 50000 else "single_run_within_thresholds")
    elif not errors:
        result["status"] = "functional_checks_only"
    return result


def report(path):
    try:
        return inspect_run(path)
    except (ValueError, KeyError, TypeError, IndexError, csv.Error, OSError) as exc:
        return dict(run=path.name, status="invalid", errors=[str(exc)])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runs", nargs="+", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    reports = [report(root) for root in args.runs]
    args.out.write_text(json.dumps(reports, ensure_ascii=False, indent=2)+"\n", encoding="utf-8")
    for item in reports:
        print(item["run"], item["status"], *item["errors"])
