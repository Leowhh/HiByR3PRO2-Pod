#!/usr/bin/env python3
"""Audit complete alternating rounds. Do not infer original-player pan timing."""
import argparse
import collections
import csv
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import shlex
import statistics
import subprocess
import sys

from fb_layout import PAGE_BYTES, capture_ok
from interaction_report import CONFIG, read, report
from profile_bounds import home_progress, motion_records

HERE = Path(__file__).resolve().parent
SKILL = HERE.parents[2]/".trae/skills/r3-device-perf-ab/scripts/ac5_summary.py"
BASE = "32f9d9884494b7c1e437ae3f3267c35a"
ZERO = "60b91f7fbc4274ddfac489df6c1a3ce5"
SCENES = ("songs", "albums", "search", "transition")
ARMS = {"b":"original_profile","p":"candidate_profile","c":"candidate_evdev","l":"legacy_evdev"}


def save(path, obj):
    path.write_text(json.dumps(obj,ensure_ascii=False,indent=2)+"\n")


def profile_times(log, percentile):
    """Whole log, integer-ms timings. A logged flip duration is not a pan interval."""
    samples = [tuple(map(int, fields)) for fields in re.findall(
        r"^frame \d+ t=\d+ms dur (\d+)ms flip (\d+)ms",log,re.M)]
    if not samples: return None
    def stats(values):
        return dict(n=len(values),p50_ms=percentile(values,.50),p95_ms=percentile(values,.95),
                    p99_ms=percentile(values,.99),max_ms=max(values))
    return dict(flip=stats([b for a,b in samples]),draw_plus_flip=stats([a+b for a,b in samples]))


def trace_check(trace, scene, plan):
    actions = [s for s in trace.splitlines() if s.startswith('ACTION ')]
    expected = [s for s in plan.splitlines() if s.startswith('ACTION ')]
    other = lambda txt:[s for s in txt.splitlines() if not s.startswith("EVINJ ")]
    if actions!=expected or other(trace)!=other(plan):
        return "wrong action order, length or script"
    events = [s.split() for s in trace.splitlines() if s.startswith('EVINJ ')]
    if len(events)!=len(actions)*2:
        return "missing or extra injected contacts"
    prior = 0
    for i,a in enumerate(actions):
        down,up = events[i*2:i*2+2]
        if (len(down)!=8 or len(up)!=4 or down[1]!='down' or up[1]!='up'
                or down[3:]!=a.split()[4:9] or down[2]!=up[3]
                or not prior < int(down[2]) < int(up[2])):
            return f"bad injector clock or coordinates at action {i+1}"
        prior = int(up[2])
    return None


def check(folder, scene, arm, version, digest, planned, ac5):
    errors = []
    item = dict(run=folder.name, arm=arm, scene=scene, errors=errors)
    if not folder.is_dir():
        errors.append("missing run")
        return item
    m = json.loads(read(folder/"run.json") or "{}")
    build = "baseline" if arm=="b" else version
    md5 = BASE if arm=="b" else digest
    exe = f"/usr/data/r3dev/qa/{build}/r3player"
    pid = str(m.get("Running",""))
    con = read(folder/"run-console.txt")
    log = read(folder/"player.log")
    env = {k:v for k,v in re.findall(r"^export (\w+)=(\S+)$",read(folder/"qa.env"),re.M)}
    ident = read(folder/"identity.txt").splitlines()
    item.update(md5=m.get("ExpectedMd5"),started=m.get("Started"),seconds=m.get("Seconds"))
    if (m.get("Build")!=build or m.get("ExpectedMd5")!=md5 or m.get("Exe")!=exe
            or m.get("Completed") is not True or m.get("TimedOut") is not False or "Failure" in m
            or not pid.isdecimal() or f"instances=1 pids={pid}" not in con.splitlines()
            or not all(s in ident for s in [f"pid={pid}",f"exe={exe}",f"md5={md5}  /proc/{pid}/exe"])
            or "QA_RUN_DONE" not in con.splitlines() or "__QA_EXIT=0" not in con.splitlines() or "QA_ERROR" in con):
        errors.append("incomplete run or unverified single process")
    hashes = {f:h for h,f in re.findall(r"^([a-f0-9]{32})\s+/usr/data/r3dev/([\w.]+)$",con,re.M)}
    if hashes!={**CONFIG,"state.txt":ZERO} or not re.search(r"scan done .*5015 tracks.*changed: false",log):
        errors.append("config mismatch, library changed or scan incomplete")
    extended="EXTENDED_V3" in planned.splitlines()
    injector="c9f74f7563814d5d5e95a459f4cd7fac" if extended else "ac19d7ac434b57236b94d70f845de8a4"
    if (env.get("R3_BIN")!=exe or env.get("R3_EXPECT_MD5")!=md5 or env.get("R3_SCENE")!=scene
            or env.get("R3_PROF")!="1" or env.get("R3_SETTLE")!="45"
            or env.get("R3_QA_INJECTOR_MD5")!=injector
            or env.get("R3_QA_EXTENDED")!=("1" if extended else None)
            or env.get("R3_QA_PROFILE_BOUNDS")!=("1" if extended and arm in "bp" else None)
            or env.get("R3_SAMPLE_INTERVAL")!="0.25"
            or (env.get("R3_UX_LEGACY")=="1")!=(arm=="l")
            or (env.get("R3_UXPROBE")=="1")!=(arm in "cl")
            or (env.get("R3_PROF_VERBOSE")=="1")!=(arm in "bp")
            or any(k in env for k in ("R3_MEMPROF","R3_LIBPROF","R3_DUMP","R3_ALLOC_LOG",
                                       "R3_QA_SEEK","R3_UXINPUT","R3_UX_STALL","R3_QA_CHECK","R3_UX_TASKS"))):
        errors.append("wrong mode, fixture, diagnostic switches or settle")
    if m.get("Scene")!=scene or m.get("RunId")!=folder.name:
        errors.append("run metadata mismatch")
    trace=read(folder/"touch-events.log")
    stripped=trace
    if extended and arm in "bp":
        stripped="\n".join(s for s in trace.splitlines() if not s.startswith("PROFILE_BYTES "))
        profile=motion_records((folder/"player.log").read_bytes(),trace,scene,ac5.percentile)
        item["during_motion"]=profile
        if profile["records"]<300: errors.append("fewer than 300 in-motion profile records")
    trace_error = trace_check(stripped,scene,planned)
    if trace_error: errors.append(trace_error)
    raw = folder/"final.raw"
    have_frame = raw.is_file() and raw.stat().st_size == PAGE_BYTES
    if not have_frame or not (folder/"final.png").is_file() or not capture_ok(read(folder/"capture.txt")):
        errors.append("missing post-run image")
    if re.search(r"panic|underrun|out of memory|writer unavailable|write failed|segfault|worker failed|audio: .*rc=-",log,re.I):
        errors.append("runtime error")
    if read(folder/"device-tail.txt").strip(): errors.append("inspect kernel messages")
    state = read(folder/"state.txt").splitlines()
    if "vol=0" not in state: errors.append("unexpected volume")
    queries = [s[3:] for s in state if s.startswith("sh=")]
    if scene=="search" and queries!=["dzq"]:
        errors.append("wrong saved query")
    item["query"] = queries[:1]
    item["audio_starts"] = log.count("audio: start rc=0")
    if bool(item["audio_starts"]) != (scene=="transition"):
        errors.append("unexpected playback state")
    if scene=="transition" and have_frame:
        item["home_progress"]=home_progress(raw.read_bytes())
        if not item["home_progress"]["recognized"]:errors.append("not on the expected home page")
        if ("cur=218" not in state or "sel=218" not in state or
                not any(re.fullmatch(r"pos=(19\d|20\d)",s) for s in state)):
            errors.append("unexpected final track or seek position")
        if item["audio_starts"]<5:errors.append("fewer than five audio starts")
    mem=list(csv.DictReader(read(folder/"memory.csv").splitlines()))
    rss=[int(r["rss_kb"]) for r in mem if r.get("rss_kb","").isdigit()]
    if not rss: errors.append("no memory samples")
    else: item["peak_rss_kb"]=max(rss)
    item["trace_sha256"]=hashlib.sha256((folder/"touch.sh").read_bytes()).hexdigest()
    item["mode"] = {k:v for k,v in env.items() if k.startswith("R3_UX") or k.startswith("R3_PROF")}
    if arm in "bp":
        item["profile"]=ac5.summarize_run(folder,md5,"dzq" if scene=="search" else None,
                                            scene=="transition",300)
        item["profile_routes"]=dict(collections.Counter(re.findall(r"^frame .* route=(\w+)",log,re.M)))
        item["profile_times"]=profile_times(log,ac5.percentile)
        if item["profile"]["error_lines"]: errors.append("profiler detected runtime errors")
        item["scope"]="All profiler rows including launch; does not certify active frame count or latency"
        if (folder/"uxframes.csv").exists(): errors.append("unexpected probe")
    else:
        ir=report(folder)
        errors.extend(ir["errors"])
        item.update(status=ir["status"],moving_frames=ir.get("moving_frames"),queue=ir.get("queue"))
        if "interaction" in ir:
            item["window"]={k:v for k,v in ir["interaction"].items() if k!="top20"}
            item["phases"]={k:{n:v for n,v in ph.items() if n!="top20"} for k,ph in ir["phases"].items()}
            item["first_ready_us"]={s["action"]:s["ready_from_down_us"] for s in ir["segments"]
                                   if "ready_from_down_us" in s and s["round"]==1}
        else: errors.append("no interaction windows")
    return item


def run(args):
    skill_path=args.skill
    spec=importlib.util.spec_from_file_location("ac5",skill_path)
    ac5=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(ac5)
    out=args.out
    out.mkdir(parents=True,exist_ok=True)
    version=args.version
    prefix="ab"+version[1:]
    plans={scene:subprocess.check_output(["sh",str(HERE/"stress20.sh"),"--plan"],text=True,
                 env=dict(os.environ,R3_SCENE=scene,R3_QA_EXTENDED=str(int(args.extended)))) for scene in SCENES}
    root=args.root/"runs"
    names=[shlex.split(line)[0] for path in args.plan for line in read(path).splitlines()
           if line.strip() and not line.lstrip().startswith('#')]
    if not names or len(names)!=len(set(names)):
        raise ValueError("missing or duplicated run names in plan")
    extras=sorted(p.name for p in root.glob(prefix+"-*") if p.name not in names)
    manifest=[]
    blocks=collections.defaultdict(list)
    for name in names+extras:
        match=re.fullmatch(prefix+r"-(songs|albums|search|transition)-([bpcl])([1-9]\d*)",name)
        if not match:
            manifest.append(dict(run=name,errors=["unrecognised run name"]))
            continue
        scene,arm,index=match.groups()
        try:
            item=check(root/name,scene,arm,version,args.md5,plans[scene],ac5)
            expected={"R3_PROF":"1"}
            if arm!="b":expected["R3_UX_FRAME"]=str(args.frame)
            if arm in "bp":expected["R3_PROF_VERBOSE"]="1"
            if arm in "cl":expected.update(R3_UXPROBE="1",R3_UX_DUMP_AT="9999999")
            if arm=="l":expected["R3_UX_LEGACY"]="1"
            if item.get("mode")!=expected:item["errors"].append("nonstandard matrix flags")
        except (OSError,ValueError,KeyError,IndexError,TypeError) as err:
            item=dict(run=name,scene=scene,arm=arm,errors=[str(err)])
        if name in extras: item["errors"].append("run not in plan")
        item["round"]=int(index)
        manifest.append(item)
        blocks[scene,index].append(item)
    def bad(item,reason):
        if reason not in item["errors"]: item["errors"].append(reason)
    for group in blocks.values():
        if [r["arm"] for r in group]!=list("bpcl"):
            for r in group:bad(r,"incomplete block or wrong arm order")
        if all(r.get("started") for r in group) and any(a["started"]>=b["started"] for a,b in zip(group,group[1:])):
            for r in group:bad(r,"actual start order mismatch")
    # Each scenario has its own predeclared action list. A failed pilot may
    # have used a different trace; it must remain invalid and visible, while
    # all accepted arms for a given scenario require the same script bytes.
    for scene in SCENES:
        comparable=[r for r in manifest if r.get("scene")==scene and not r["errors"]]
        if len({r["trace_sha256"] for r in comparable})>1:
            for r in comparable:bad(r,"the installed trace changed within this scene")
    for arm in ARMS:
        modes={json.dumps(r["mode"],sort_keys=True) for r in manifest if r.get("arm")==arm and "mode" in r}
        if len(modes)>1:
            for r in manifest:
                if r.get("arm")==arm:bad(r,"switches changed across rounds")
    save(out/"runs.json",manifest)
    aggregate=dict(schema="r3-matrix/v2",version=version,md5=args.md5,arms=ARMS,scenes={},
                   target_fps=60,max_whole_us=16666,
                   notes=["Original player has no UX CSV. No original pan/latency estimate.",
                          "P vs B is on all log rows. Probe-only C/L windows are separate.",
                          "All attempts retained, including incomplete and threshold misses."],
                   invalid={r["run"]:r["errors"] for r in manifest if r["errors"]})
    for scene in SCENES:
        rows=[r for r in manifest if r.get("scene")==scene]
        rounds=[int(i) for (s,i),g in blocks.items() if s==scene and len(g)==4 and all(not r["errors"] for r in g)]
        # An invalid arm cannot be paired with another round. Continue to
        # report the original single-arm samples, including every miss.
        by={k:[r for r in rows if r["arm"]==k and r["round"] in rounds] for k in ARMS}
        info=aggregate["scenes"][scene]=dict(complete_rounds=rounds,valid={k:len(v) for k,v in by.items()},
            unpaired=[r["run"] for r in rows if not r["errors"] and r["round"] not in rounds])
        info["all_blocks_complete"]=len(rounds)>=3 and all(len(v)==len(rounds) for v in by.values())
        for k in ("c","l"):
            if not by[k]: continue
            ws=[r["window"] for r in by[k]]
            info[k]=dict(frames=sum(w["frames"] for w in ws),
                counts={n:sum(w[n] for w in ws) for n in ("over_16129","over_16234","over_16666","over_33000","over_50000")},
                intervals=sum(w["interval"]["n"] for w in ws),
                strict_60_each=[w["over_16666"]==0 for w in ws],
                continuous_60_intervals=[w["continuous_60_intervals"] for w in ws],
                worst_interval_us=max(w["interval"]["max_us"] for w in ws),
                input_p95_us=[w["input_to_flip"]["p95_us"] for w in ws],
                worst_input_us=max(w["input_to_flip"]["max_us"] for w in ws),
                summaries={n:{key:statistics.median(w[n][key] for w in ws)
                              for key in ("p50_us","p95_us","max_us")}
                           for n in ("interval","input_to_flip","draw","present")})
        if min(len(by["b"]),len(by["p"]))>=3:
            cmd=[sys.executable,str(skill_path),"--runs-root",str(root),
                 "--baseline",*[r["run"] for r in by["b"]],"--candidate",*[r["run"] for r in by["p"]],
                 "--baseline-md5",BASE,"--candidate-md5",args.md5,"--min-frames","300",
                 "--output",str(out/(scene+"-ac5.json"))]
            if scene=="search":cmd.extend(["--expected-query","dzq"])
            if scene=="transition":cmd.append("--require-audio")
            subprocess.run(cmd,check=True,stdout=subprocess.DEVNULL)
            a=ac5.summarize_group([r["profile"] for r in by["b"]])
            b=ac5.summarize_group([r["profile"] for r in by["p"]])
            delta={k:(b[k]/a[k]-1)*100 for k in a if a[k]>0}
            info["profile"]=dict(original=a,candidate=b,change_percent=delta,
                hotspot_improved=any(delta.get(k,0)<=-15 for k in ("draw_median_ms","rss_peak_kb")),
                regression_limits=delta.get("draw_median_ms",100)<=5 and delta.get("draw_p95_ms",100)<=10,
                worst_draw_ms={k:max(r["profile"]["draw_max_ms"] for r in by[k]) for k in ("b","p")})
            if args.extended:
                info["profile"]["motion_record_counts"]={
                    k:[r["during_motion"]["records"] for r in by[k]] for k in ("b","p")}
                info["profile"]["during_motion_medians"]={
                    k:{metric:{field:statistics.median(r["during_motion"][metric][field] for r in by[k])
                               for field in ("p50_ms","p95_ms","p99_ms","max_ms")}
                       for metric in ("draw","logged_flip","draw_plus_flip")} for k in ("b","p")}
            if all(r["profile_times"] and r["profile_times"]["flip"]["n"]==r["profile"]["frames"]
                   for k in ("b","p") for r in by[k]):
                info["profile"]["coarse_timing_medians"]={
                    k:{metric:{field:statistics.median(r["profile_times"][metric][field] for r in by[k])
                               for field in ("p50_ms","p95_ms","p99_ms","max_ms")}
                       for metric in ("flip","draw_plus_flip")} for k in ("b","p")}
    save(out/"summary.json",aggregate)
    print(version,len(manifest),"attempts;",len(aggregate["invalid"]),"invalid or uncollected")
    for k,v in aggregate["scenes"].items():
        print(k,v["valid"],v.get("c",{}).get("input_p95_us"),v.get("profile",{}).get("change_percent",{}))
    for k,v in list(aggregate["invalid"].items())[:6]:print(k,v)


if __name__=="__main__":
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--root",type=Path,required=True)
    ap.add_argument("--out",type=Path,required=True)
    ap.add_argument("--plan",type=Path,required=True,nargs="+")
    ap.add_argument("--version",required=True)
    ap.add_argument("--md5",required=True)
    ap.add_argument("--skill",type=Path,default=SKILL)
    ap.add_argument("--extended",action="store_true")
    ap.add_argument("--frame",type=int,choices=[0,1],default=1)
    run(ap.parse_args())
