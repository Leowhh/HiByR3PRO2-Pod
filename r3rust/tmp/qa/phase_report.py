#!/usr/bin/env python3
"""Reconcile every measured inter-pan interval with the labelled windows.

A dominant measured stage is a location, not a causal explanation. CSV wall
times for a UI draw include preemption. Never delete a held contact or a
wait for a search result from the acceptance data.
"""
import argparse
from collections import Counter, defaultdict
import csv
import json
from pathlib import Path

from interaction_report import pairs, report, timings
from uxframes_summary import distribution, TARGET_FPS


def classify(a, b, action):
    gap=b["flip_mono_us"]-a["flip_mono_us"]
    stages={k:b[k] for k in ("select_us","input_stage_us","actions_us","poller_us",
            "script_us","persist_us","trim_us","scan_us","draw_us","present_us")}
    stages["prior_to_loop_us"]=b["prior_to_loop_us"]
    residue=gap-sum(stages.values())
    stages["unmeasured"]=max(0,residue)
    stage,largest=max(stages.items(),key=lambda x:x[1])
    draw_cpu=b["draw_cpu_us"]
    draw_off_cpu=max(0,b["draw_us"]-draw_cpu)
    event_wait=b["first_event_mono_us"]-a["flip_mono_us"] if b["event_time_valid"] else None
    detail=stage
    if stage=="draw_us":
        # Nested times are not added to the parent. The library fields can
        # be absent when a drawer or a route snapshot covers the library.
        parts={k:b[k] for k in ("lib_sync_us","lib_art_poll_us","lib_chrome_us",
                                "lib_list_us","lib_index_us","capture_us")}
        part,duration=max(parts.items(),key=lambda x:x[1])
        detail=part if duration*2 >= largest else "draw_other"
    if stage in ("prior_to_loop_us","select_us"):
        if a["group_pending"] or a["search_pending"]:
            detail="results_pending"
        elif event_wait is not None and event_wait>=16129 and b["gesture_phase"]==3:
            detail="awaiting_release"
        elif stage=="prior_to_loop_us":
            detail="preceding_loops"
    # Avoid attributing a mixed gap to a tiny stage or assigning a specific
    # task to all the earlier non-presenting iterations.
    located=(detail not in ("unmeasured","preceding_loops") and largest*3>=gap)
    # A timely call can still return late. These two labels identify which
    # side of the ioctl crossed the budget, without guessing the root cause.
    until_pan=gap-b["present_us"]
    return dict(seq=b["seq"],gesture=b["gesture_id"],action=action,interval_us=gap,
                previous_return_to_pan_start_us=until_pan,
                late_before_pan=until_pan*TARGET_FPS>1_000_000,
                dominant=stage,detail=detail,located=located,largest_us=largest,
                draw_off_cpu_us=draw_off_cpu,draw_cpu_us=draw_cpu,
                flip_cpu_us=b["flip_cpu_us"],from_previous_to_input_us=event_wait,
                input_to_flip_us=b["input_to_flip_return_us"],residual_us=residue,
                **{k:v for k,v in stages.items() if k!="unmeasured"})


def summary(gaps):
    return dict(interval=distribution(gaps),
                **{f"over_{v}":sum(g>v for g in gaps) for v in (16129,16234,16666,33000,50000)})


def input_pipeline(row, action):
    """Decompose one input-bearing pan, including the first frame of a gesture.

    The timestamp is the *earliest* event consumed since the previous pan.
    draw_us measures wall time. Do not add the CPU time to that interval.
    """
    start=row["first_event_mono_us"]
    read=row["input_age_at_read_us"]
    draw_at=row["input_to_draw_us"]
    pan_at=row["pan_start_us"]-start
    total=row["flip_mono_us"]-start
    parts=dict(before_read_us=read,read_to_draw_us=draw_at-read,
               draw_us=row["draw_us"],draw_end_to_pan_us=pan_at-draw_at-row["draw_us"],
               present_us=row["present_us"])
    if (not row["input_events"] or row["event_time_valid"]!=1 or start<=0 or
            min(parts.values())<0 or sum(parts.values())!=total or
            total!=row["input_to_flip_return_us"]):
        raise ValueError(("inconsistent input pipeline",row["seq"]))
    return dict(seq=row["seq"],gesture=row["gesture_id"],action=action,
                phase=row["gesture_phase"],events=row["input_events"],**parts,
                input_to_pan_start_us=pan_at,input_to_flip_return_us=total,
                dominant=max(parts,key=parts.get),draw_cpu_us=row["draw_cpu_us"])


def input_stats(items):
    fields=("before_read_us","read_to_draw_us","draw_us","draw_end_to_pan_us",
            "present_us","input_to_pan_start_us","input_to_flip_return_us")
    values={k:distribution([r[k] for r in items]) for k in fields}
    return dict(**values,over_32000=sum(r["input_to_flip_return_us"]>32000 for r in items),
                over_50000=sum(r["input_to_flip_return_us"]>50000 for r in items),
                worst=max(items,key=lambda r:r["input_to_flip_return_us"],default=None))


def seek_progress(segment, rows):
    """Measure the first later displayed position beyond the requested one.

    Include post-window progress ticks for this functional observation only.
    Do not feed them back into the frame-time or input-latency denominator.
    """
    group=[r for r in rows if r["gesture_id"]==segment["interaction_id"]]
    up,=[r for r in group if r["gesture_phase"]==3]
    target=up["play_pos_frames"]
    rate=up["play_rate"]
    if target<=0 or rate<=0: raise ValueError("seek has no display target")
    later=[r for r in group if r["seq"]>up["seq"]]
    advances=[]
    last=target
    for r in later:
        if r["play_pos_frames"]>last and r["play_rate"]==rate:
            last=r["play_pos_frames"]
            advances.append(r["flip_mono_us"]-segment["injected_up_us"])
    return dict(round=segment["round"],release_seq=up["seq"],target_frames=target,
                rate=rate,after_release_in_window=segment["last_seq"]-up["seq"],
                first_advance_us=advances[0] if advances else None,
                second_advance_us=advances[1] if len(advances)>1 else None,
                advances=len(advances),minimum_delta_frames=min(
                    (r["play_pos_frames"]-target for r in later),default=None))


def summarize_run(folder):
    data=report(folder)
    if data["errors"] or "interaction" not in data: raise ValueError((folder.name,data["errors"]))
    with (folder/"uxframes.csv").open(newline="") as f:
        rows=[{k:int(v) for k,v in row.items()} for row in csv.DictReader(f)]
    windows={}
    contacts={}
    for s in data["segments"]:
        if s["action"]=="unlock" or (s["action"]=="library" and data["scene"]!="transition"):
            continue
        for seq in range(s["first_seq"],s["last_seq"]+1):
            if seq in contacts: raise ValueError("overlapping active windows")
            contacts[seq]=s["action"]
            # Do not bridge two actions, even though the first frame has a latency.
            if seq!=s["first_seq"]: windows[seq]=s["action"]
    full=timings([rows])
    outside=[]
    missed=[]
    for a,b in pairs(rows):
        gap=b["flip_mono_us"]-a["flip_mono_us"]
        if b["seq"] not in windows: outside.append(gap)
        elif gap*TARGET_FPS>1_000_000: missed.append(classify(a,b,windows[b["seq"]]))
    longs=[r for r in missed if r["interval_us"]>33000]
    idle=summary(outside)
    active=data["interaction"]
    latencies=[input_pipeline(r,contacts[r["seq"]]) for r in rows
               if r["seq"] in contacts and r["input_events"]]
    pipeline=input_stats(latencies)
    if pipeline["input_to_flip_return_us"]!=active["input_to_flip"]:
        raise ValueError((folder.name,"latency reconciliation"))
    seeks=[seek_progress(s,rows) for s in data["segments"] if s["action"]=="seek"]
    # A repeated static target while awaiting a seek cannot be used to
    # satisfy the frame minimum. Show the count even without ANY seek frame.
    outside_seek=sum(action!="seek" for action in contacts.values())
    if data["scene"]=="transition" and (outside_seek<300 or len(seeks)!=5):
        raise ValueError((folder.name,"insufficient transition coverage without seeks"))
    for k in ("over_16129","over_16234","over_16666","over_33000","over_50000"):
        if active[k]+idle[k]!=full[k]: raise ValueError((folder.name,"gap reconciliation",k))
    if (len(windows)!=active["interval"]["n"] or len(longs)!=active["over_33000"]
            or len(missed)!=active["over_16666"]):
        raise ValueError("inconsistent window length")
    compact=lambda w:{k:v for k,v in w.items() if k!="top20"}
    return dict(run=folder.name,scene=data["scene"],full_including_idle=compact(full),
                active=compact(active),outside_and_between=idle,
                seek_progress=seeks,active_frames_without_seek=outside_seek,
                missed_60=missed,missed_by_action=Counter(r["action"] for r in missed),
                missed_before_pan=sum(r["late_before_pan"] for r in missed),
                missed_within_pan=sum(not r["late_before_pan"] for r in missed),
                gt33_by_detail=Counter(r["detail"] for r in longs),
                gt33_located=sum(r["located"] for r in longs),longs=longs,
                input_pipeline=pipeline,latencies=latencies)


def tasks(folder):
    check=report(folder)
    if check.get("status")!="diagnostic_only" or check["errors"]:
        raise ValueError("requires a valid diagnostic-only run")
    with (folder/"uxtasks.csv").open(newline="") as f:
        events=list(csv.DictReader(f))
    grouped=defaultdict(list)
    for e in events:
        if (int(e["start_us"])<=0 or int(e["duration_us"])<0 or e["result"] not in ("0","1")
            or not e["name"] or not e["phase"]):
            raise ValueError("invalid event")
        grouped[e["phase"]+"/"+e["name"]].append(e)
    result={}
    for key,g in grouped.items():
        result[key]=dict(durations=distribution([int(e["duration_us"]) for e in g]),
                         negative_results=sum(e["result"]=="0" for e in g),
                         items_max=max(int(e["items"]) for e in g),items_last=int(g[-1]["items"]),
                         bytes_max=max(int(e["bytes"]) for e in g))
    counts=check["tasks"]
    return dict(run=folder.name,counts=counts,complete=counts["dropped"]==0,events=result)


def main():
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--runs",type=Path,required=True)
    ap.add_argument("--out",type=Path,required=True)
    ap.add_argument("--matrix",type=Path,help="runs.json from matrix_report")
    ap.add_argument("--tasks",action="store_true")
    ap.add_argument("ids",nargs="*")
    args=ap.parse_args()
    output=args.out
    output.mkdir(parents=True,exist_ok=True)
    ids=args.ids
    if args.matrix:
        ids.extend(r["run"] for r in json.loads(args.matrix.read_text())
                   if r.get("arm") in ("c","l") and not r["errors"])
    if not ids or len(ids)!=len(set(ids)):ap.error("missing or duplicate runs")
    records=[]
    long_rows=[]
    missed_rows=[]
    latency_rows=[]
    for name in ids:
        item=(tasks if args.tasks else summarize_run)(args.runs/name)
        for row in item.pop("longs",[]):long_rows.append(dict(run=name,**row))
        for row in item.pop("missed_60",[]):missed_rows.append(dict(run=name,**row))
        for row in item.pop("latencies",[]):latency_rows.append(dict(run=name,**row))
        records.append(item)
    for filename, rows in (("long-intervals.csv",long_rows),("missed-60.csv",missed_rows),
                           ("input-pipeline.csv",latency_rows)):
        if rows:
            with (output/filename).open("w",newline="") as f:
                writer=csv.DictWriter(f,fieldnames=list(rows[0]))
                writer.writeheader()
                writer.writerows(rows)
        elif not args.tasks:
            # An empty rerun must not leave a stale report from another set of runs.
            (output/filename).write_text("")
    (output/"summary.json").write_text(json.dumps(records,ensure_ascii=False,indent=2)+"\n")
    if args.tasks:
        print(len(records), "diagnostic runs,", sum(r["counts"]["dropped"] for r in records),
              "task events dropped (not a frame-time analysis)")
        return
    print(len(records),"runs,",len(long_rows),"active intervals >33ms,",
          sum(r["located"] for r in long_rows),"with a dominant measured stage")


if __name__=="__main__":
    main()
