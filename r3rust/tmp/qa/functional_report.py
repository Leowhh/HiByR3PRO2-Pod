"""Functional-only checks. Never use captured or annotated gestures for timing."""
from itertools import groupby
import gzip
import re

from fb_layout import visible_pixels

EXPECTED = {
    "gestures": "unlock library cancel_hold reverse vertical_edge fast rubber grid album back_detail back_home",
    "cue": "unlock player play queue close scrub next prev next flac mp3 pause",
    "keyboard": "unlock library keyboard d e n g cancel keyboard d e n g z i q i confirm",
}


def check_run(root, result, rows, trace, log):
    scene = result["scene"]
    errors = result["errors"]
    checks = re.findall(r"^CHECK (\d+) (\w+) (.*)$", trace, re.M)
    groups = {i:list(g) for i,g in groupby(rows, key=lambda r:r["gesture_id"]) if i}
    order = EXPECTED[scene].split()
    if ([int(i) for i,n,a in checks] != list(range(1,len(order)+1))
            or [n for i,n,a in checks] != order or list(groups) != list(range(1,len(order)+1))):
        errors.append("incomplete functional action sequence")
    data = result["actions"] = []
    for gid, group in groups.items():
        if gid > len(checks): break
        name, args = checks[gid-1][1:]
        ups = [r for r in group if r["gesture_phase"] == 3]
        last = group[-1]
        coords = args.split()[1:]
        multi = args.split()[0].endswith("evtrace")
        x,y = map(int,coords[-4:-2] if multi else coords[2:4])
        if len(ups) != 1 or (ups[0]["touch_x"],ups[0]["touch_y"]) != (x,y):
            errors.append(f"{gid} {name}: ended at wrong coordinates or duplicate UP")
        pos = [r["scroll_px"] for r in group]
        play = [r["play_pos_frames"] for r in group if r["playing"]]
        advances = sum(b>a for a,b in zip(play,play[1:]))
        data.append(dict(id=gid,action=name,seq=[group[0]["seq"],last["seq"]],
                         moves=last["gesture_moves"],up=[x,y],route=last["route_code"],
                         tab=last["lib_tab"],scope=last["scoped"],count=last["view_count"],
                         scroll=[pos[0],min(pos),max(pos),pos[-1]], advances=advances,
                         keyboard=last["keyboard"],playing=last["playing"]))
        if name in ("play","scrub","next","prev","flac","mp3") and (advances<2 or not last["playing"]):
            errors.append(f"{gid} {name}: no sustained progress")
        if name == "pause" and last["playing"]: errors.append("player not paused")
        if name in ("cancel_hold","vertical_edge","reverse","fast","rubber"):
            if last["route_code"] != 1 or last["lib_tab"] != 0 or last["scoped"]:
                errors.append(name+": unexpected activation")
            if name!="cancel_hold" and min(pos)==max(pos): errors.append(name+": no movement")
        if name=="reverse" and (last["gesture_moves"]!=64 or max(pos)-pos[-1]<100):
            errors.append("missed reversal")
        if name in ("grid","back_detail","album") and (last["route_code"]!=1 or
                last["scoped"]!=int(name=="album") or (name!="album" and last["lib_tab"]!=1)):
            errors.append(name+": incorrect detail navigation")
        if name=="back_home" and last["route_code"]!=0: errors.append("edge return failed")
        if name=="keyboard" and last["keyboard"]!=1: errors.append("expected keyboard")
        if name in ("confirm","cancel") and (last["keyboard"] or last["route_code"]!=1):
            errors.append(name+": keyboard did not dismiss")
        if name=="cancel" and last["view_count"]!=5015: errors.append("cancel changed results")
        if name=="confirm" and (last["search_pending"] or last["view_count"]!=134):
            errors.append("confirmed artist did not publish 134 results")
    shots = result["shots"] = re.findall(r"^SHOT (\d+) (\w+)$",trace,re.M)
    if not shots or any(not (root/"shots"/(name+".png")).exists() for _,name in shots):
        errors.append("missing framebuffer evidence")
    if scene=="gestures" and ("audio: start" in log or any(r["route_code"]==2 for r in rows)):
        errors.append("unexpected playback during gesture test")
    if scene=="gestures":
        def region(name,y0,y1):
            pixels = gzip.decompress((root/"shots"/(name+".raw.gz")).read_bytes())
            return visible_pixels(pixels,y0,y1)
        press=tuple(region("library",146,196))
        diff=result["pixel_deltas"] = dict(
            pressed=sum(a!=b for a,b in zip(press,region("held",146,196))),
            cancelled=sum(a!=b for a,b in zip(press,region("cancelled",146,196))),
            settled=sum(a!=b for a,b in zip(region("returned",80,675),region("settled",80,675))))
        if not diff["pressed"] or diff["cancelled"] or diff["settled"]:
            errors.append("missing press feedback or stale pixels after cancellation/return")
    if scene=="keyboard":
        saved = (root/"state.txt").read_text()
        cancelled = (root/"shots/cancel.txt").read_text()
        if re.search(r"^sh=.+$", cancelled, re.M): errors.append("cancel committed input")
        if not re.search("^sh=邓紫棋$", saved, re.M): errors.append("unexpected committed text")
    if scene=="cue":
        snap = (root/"shots/home.txt").read_text()
        if "pos=527" not in snap.splitlines(): errors.append("restored offset changed before playback")
        if "qidx=343,344,54,0" not in snap.splitlines(): errors.append("lost distinct CUE queue entries on save")
        targets = [int(t) for t in re.findall(r"qa_seek request id=\d+ target=(\d+)",log)]
        result["seek_target_frames"] = targets
        # 527s resume, 230/340 of CUE track 2 (UI uses a 1024-step slider),
        # next, previous, next. Only one drag should reach the audio worker.
        rate = 44100
        length = 1215053 * rate // 1000 - 521546 * rate // 1000
        scrub = 521 + length * (230*1024//340) // 1024 // rate
        if targets != [t*rate for t in (527,scrub,1215,521,1215)]:
            errors.append("wrong CUE resume, seek or track change")
        if not all(ext in log.lower() for ext in (".wav ch=", ".flac flac", ".mp3 mp3")):
            errors.append("missing WAV, FLAC or MP3 playback")
        for name, cur in (("track2",343), ("track3",344), ("previous",343), ("flac",54), ("mp3",0)):
            if f"cur={cur}" not in (root/"shots"/(name+".txt")).read_text().splitlines():
                errors.append(name+": unexpected current track")
    result["status"] = "functional_issues" if errors else "functional_checks_only"
    return result
