#!/usr/bin/env python3
"""Compare predeclared evdev toggle pairs on one executable, retaining failures.

Consumes a JSON array of arms, e.g. analysis/experiments-r101.json. An arm
points to its adjacent control; the middle repetition may run in reverse.
Percentiles come from interaction_report. Cross-run summaries use medians.
"""
import argparse
import csv
import hashlib
import json
import os
from pathlib import Path
import re
import statistics
import subprocess

from device_run import FEATURES
from interaction_report import read, report
from matrix_report import HERE, check, save
from phase_report import seek_progress
from uxframes_summary import distribution


def stats(values):
    return distribution(list(values))


def flatten(window):
    result = {name: window[name] for name in
              ("frames", "over_16129", "over_16234", "over_16666", "over_33000", "over_50000")}
    for src, key in (("draw","draw"), ("present","present"), ("interval","gap"), ("input_to_flip","input")):
        for label in ("p50_us", "p95_us", "max_us"):
            result[key+"_"+label] = window[src][label]
    return result


def measure(folder):
    ir = report(folder)
    if ir["errors"] or ir["status"] not in ("thresholds_missed","single_run_within_thresholds"):
        raise ValueError(ir["errors"] or ir["status"])
    with (folder/"uxframes.csv").open(newline="") as f:
        rows = {int(r["seq"]): {k:int(v) for k,v in r.items()} for r in csv.DictReader(f)}
    out = {"all":flatten(ir["interaction"])}
    for phase, window in ir["phases"].items():
        d = out[phase] = flatten(window)
        if phase=="typing": continue
        segments = [s for s in ir["segments"] if s["action"]==phase]
        if not segments: continue
        ready = [s for s in segments if s.get("first_ready_seq") is not None]
        if ready:
            d["first_ready_us"] = ready[0]["ready_from_down_us"]
            d["first_ready_draw_us"] = rows[ready[0]["first_ready_seq"]]["draw_us"]
            d["ready_p50_us"] = statistics.median(s["ready_from_down_us"] for s in ready)
            first = [rows[s["first_ready_seq"]] for s in ready]
            for metric in ("search_compute_us","search_cache_bytes","search_order_hit",
                           "album_lookup_us","album_measure_us","album_draw_us","album_blit_us"):
                if metric in first[0]:
                    d[metric] = statistics.median(r[metric] for r in first)
            if phase=="grid": d["first_grid_draw_us"] = d["first_ready_draw_us"]
        if phase=="play":
            s=segments[0]
            d["first_play_draw_us"] = max(rows[i]["draw_us"] for i in range(s["first_seq"],s["last_seq"]+1))
        if phase=="seek":
            progress=[seek_progress(s,rows.values()) for s in segments]
            if any(s["advances"]<2 for s in progress): raise ValueError("insufficient displayed advances")
            d["first_advance_us"]=statistics.median(s["first_advance_us"] for s in progress)
            d["worst_advance_us"]=max(s["first_advance_us"] for s in progress)
            d["after_release_frames"]=sum(s["after_release_in_window"] for s in progress)
        if phase=="albums":
            blits = [rows[i]["album_blit_us"] for s in segments
                     for i in range(s["first_seq"],s["last_seq"]+1) if rows[i]["album_blit_us"]>0]
            if blits: d["blit_us"] = stats(blits)["p50_us"]
    return out


def expected_mode(arm):
    mode = {"R3_UXPROBE":"1","R3_UX_FRAME":"1","R3_UX_DUMP_AT":"9999999","R3_PROF":"1"}
    for flag in arm["flags"]:
        if not re.fullmatch(r"--[a-z-]+",flag): raise ValueError("bad flag")
        name=flag[2:]
        if name=="heap-back":
            mode["R3_UX_HEAPBACK"]="1"
        elif name=="frame-gate":
            mode["R3_UX_FRAME"]="0"
        else:
            mode["R3_UX_"+FEATURES[name.removeprefix("no-")]]="0" if name.startswith("no-") else "1"
    return mode


def audit(root, plan, version, digest):
    if not plan or len({arm["id"] for arm in plan})!=len(plan): raise ValueError("empty or duplicate plan")
    traces = {scene:subprocess.check_output(["sh",str(HERE/"stress20.sh"),"--plan"],
              env=dict(os.environ,R3_SCENE=scene),text=True) for scene in {a["scene"] for a in plan}}
    runs={}
    comparisons={}
    for arm in plan:
        rid=arm["id"]
        if not re.fullmatch(r"[a-zA-Z0-9_.-]+", rid) or rid in (".",".."): raise ValueError("bad run id")
        folder=root/"runs"/rid
        item=runs[rid]=dict(arm=arm,errors=[])
        if not (folder/"run.json").is_file():
            item["errors"].append("uncollected")
            continue
        try:
            v=check(folder,arm["scene"],"c",version,digest,traces[arm["scene"]],None)
            item["errors"].extend(v["errors"])
            if v.get("mode")!=expected_mode(arm):item["errors"].append("flags differ from plan")
            if "--frame-priority" in arm["flags"]:
                log = read(folder/"player.log")
                if ("ux frame priority nice=0/-3 enabled=true" not in log
                    or "ux frame priority restore failed" in log or "ux frame priority unavailable" in log):
                    item["errors"].append("render priority unavailable")
            if item["errors"]:continue
            item.update(started=v["started"],trace_sha256=v["trace_sha256"],mode=v["mode"],
                        metrics=measure(folder))
            item["metrics"]["all"]["peak_rss_kb"]=v["peak_rss_kb"]
        except (OSError, ValueError, KeyError, IndexError, TypeError) as err:
            item["errors"].append(str(err))
    for arm in plan:
        if not arm["previous"]:continue
        control, test=runs[arm["previous"]],runs[arm["id"]]
        prev=control["arm"]
        if (arm["flags"]!=prev["flags"]+[arm["flag"]] or arm["run"]!=prev["run"]
                or arm["scene"]!=prev["scene"]):
            raise ValueError("comparison changes multiple flags or uses different scenes")
        code=arm["scene"]+"/"+arm["arm"]
        comp=comparisons.setdefault(code,dict(phase=arm["phase"],metric=arm["metric"],
                                             valid=[],invalid=[],pairs=[],median={}))
        if control["errors"] or test["errors"] or control["trace_sha256"]!=test["trace_sha256"]:
            comp["invalid"].append([prev["id"],arm["id"]])
            continue
        def metrics(row):
            m=row["metrics"]
            phase=m[arm["phase"]]
            return dict(target=phase[arm["metric"]],phase_draw_p95=phase["draw_p95_us"],
                        phase_input_max=phase["input_max_us"],**m["all"])
        a,b=metrics(control),metrics(test)
        comp["valid"].append(arm["run"])
        comp["pairs"].append(dict(before=prev["id"],after=arm["id"],control=a,treatment=b))
    for code, group in comparisons.items():
        pairs=group["pairs"]
        if not pairs: continue
        for key in pairs[0]["control"]:
            a,b=(statistics.median(p[side][key] for p in pairs) for side in ("control","treatment"))
            group["median"][key]=dict(before=a,after=b,change_percent=round((b/a-1)*100,3) if a else None)
    return dict(schema="r3-toggle/v1",version=version,md5=digest,runs=runs,comparisons=comparisons)


if __name__=="__main__":
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--root",type=Path,required=True)
    ap.add_argument("--plan",type=Path,required=True)
    ap.add_argument("--version",required=True)
    ap.add_argument("--md5",required=True)
    ap.add_argument("--out",type=Path,required=True)
    args=ap.parse_args()
    result=audit(args.root,json.loads(read(args.plan)),args.version,args.md5)
    result["plan_sha256"]=hashlib.sha256(args.plan.read_bytes()).hexdigest()
    save(args.out,result)
    for code,c in result["comparisons"].items():
        print(code,len(c["valid"]),c["median"].get("target"),"invalid",len(c["invalid"]))
