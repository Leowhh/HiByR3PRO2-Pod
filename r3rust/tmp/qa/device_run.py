#!/usr/bin/env python3
"""Run one labelled evdev scene with run.sh on an already prepared R3.
Do not replace the boot player or stop an unowned instance. Preserve failures.
"""
import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time
from datetime import datetime, timezone

from fb_layout import PAGE_BYTES, capture_ok
from interaction_report import PLANS, CONFIG, report

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
D = "/usr/data/r3dev"
TMP = "/tmp/r3qa95"
BASE = "32f9d9884494b7c1e437ae3f3267c35a"
ZERO = "60b91f7fbc4274ddfac489df6c1a3ce5"

# CLI switches are optional. An omitted optimisation uses the binary's
# default. Explicit --no-<switch> sets 0 for a single-variable rollback.
FEATURES = {
    "spans":"ALBUM_SPANS", "grid-warm":"GRID_WARM", "input-shade":"INPUT_SHADE",
    "search-mask":"SEARCH_MASK", "restore-order":"RESTORE_ORDER", "arcs":"ARCS",
    "reuse-metrics":"REUSE_METRICS", "album-index":"ALBUM_INDEX", "player-art":"PLAYER_ART",
    "fast-art":"FAST_ART", "panel-shade":"PANEL_SHADE", "index":"INDEX", "rowcache":"ROWCACHE",
    "text-limit":"TEXT_LIMIT", "seek-sync":"SEEK_SYNC",
    "grid-text":"GRID_TEXT", "gram-index":"GRAM_INDEX", "scope-filter":"SCOPE_FILTER",
    "packed-art":"PACKED_ART", "bands":"BANDS", "header":"HEADER",
    "dim-pairs":"DIM_PAIRS", "frame-priority":"FRAME_PRIORITY", "key-feedback":"KEY_FEEDBACK",
    "words":"WORDS", "key-warm":"KEY_WARM", "eager-assets":"EAGER_ASSETS",
}


def functional_setup(device, args, path, opts):
    """Keep audio/gesture checks separate from the measurement scripts."""
    shots = TMP + "/shots-" + args.run_id
    device.shell(f"test ! -e {shots} && command -v gzip && mkdir {shots}")
    opts.update(R3_QA_CHECK=args.check, R3_QA_SHOTS=shots)
    if args.check == "gestures":
        device.push(args.trace, TMP+"/qa-evtrace")
        device.shell("chmod 755 "+TMP+"/qa-evtrace")
        opts["R3_QA_TRACE"] = TMP+"/qa-evtrace"
    if args.check == "cue":
        # Only valid for the fixed library checked in run(). Two tracks from
        # one WAV, followed by a FLAC and an MP3. Position is absolute seconds.
        state = path/"fixture.txt"
        state.write_text("v1\ncur=343\nsel=343\npos=527\nshuffle=0\nrepeat=1\n"
                         "sort=1\nvol=0\nqueue_all=0\nqidx=343,344,54,0\n")
        device.push(state, TMP+"/cue-state.txt")
        opts.update(R3_STATE_SRC=TMP+"/cue-state.txt", R3_QA_SEEK=1)


def collect_shots(device, remote, path):
    # adbd allocates a PTY. BusyBox ls emits ANSI colours even with -1.
    names = device.shell(f"cd {remote} && printf '%s\\n' *").splitlines()
    if not names or not all(re.fullmatch(r"[a-z0-9_-]+\.(raw\.gz|txt)",n) for n in names):
        raise ValueError("unexpected screenshot directory")
    dest = path/"shots"
    dest.mkdir()
    for name in names:
        file = dest/name
        device.pull(remote+"/"+name,file)
        if name.endswith(".gz"):
            pixels = gzip.decompress(file.read_bytes())
            if len(pixels) != PAGE_BYTES:
                raise ValueError("bad capture size")
            raw = file.with_suffix("")
            raw.write_bytes(pixels)
            subprocess.run([sys.executable,str(ROOT/"tools/fb2png.py"),str(raw),
                            str(raw.with_suffix(".png"))],check=True)
            raw.unlink()
    device.shell(f"cd {remote} && rm "+" ".join(names)+f" && rmdir {remote}")


class Device:
    def __init__(self, serial):
        exe = os.getenv("ADB") or shutil.which("adb") or str(Path.home()/"Library/Android/sdk/platform-tools/adb")
        self.adb = [exe, "-s", serial]
        devices = subprocess.check_output([exe, "devices"], text=True, timeout=8)
        if [s.split() for s in devices.splitlines() if "\t" in s] != [[serial,"device"]]:
            raise ValueError("expected one authorised USB device")

    def call(self, *args, timeout=20):
        p = subprocess.run([*self.adb, *args], capture_output=True, timeout=timeout)
        if p.returncode:
            raise RuntimeError(f"{args[0]} failed: {p.stderr[:400]!r} {p.stdout[:400]!r}")
        return p.stdout.replace(b"\r\n",b"\n").decode("utf8","replace")

    def shell(self, cmd, timeout=20):
        # adb on this board does not forward a POSIX exit status.
        raw = self.call("shell", "( " + cmd + " ); echo __QA_RC=$?", timeout=timeout)
        out, sep, rc = raw.rpartition("__QA_RC=")
        if not sep or rc.strip() != "0":
            raise RuntimeError(f"device command failed: {raw[-800:]}")
        return out.strip()

    def push(self, path, target):
        self.call("push",str(path),target,timeout=40)
        digest = hashlib.md5(path.read_bytes()).hexdigest()
        if self.shell("md5sum "+target).split()[0] != digest:
            raise ValueError(f"bad transfer {target}")

    def pull(self, target, path, verify=True):
        self.call("pull",target,str(path),timeout=40)
        if verify and hashlib.md5(path.read_bytes()).hexdigest() != self.shell("md5sum "+target).split()[0]:
            raise ValueError(f"incomplete pull {target}")


def write_json(path, obj):
    path.write_text(json.dumps(obj,ensure_ascii=False,indent=2)+"\n")


def run(args):
    build = args.build
    baseline = build == "baseline"
    digest = BASE if baseline else hashlib.md5(args.binary.read_bytes()).hexdigest()
    exe = f"{D}/qa/{build}/r3player"
    injector = hashlib.md5(args.injector.read_bytes()).hexdigest()
    remote_injector = TMP+("/qa-evinj-v3" if args.extended else "/qa-evinj")
    path = args.root / "runs" / args.run_id
    path.mkdir(parents=True,exist_ok=False)
    device = Device(args.serial)
    start = time.monotonic()
    opts = dict(R3_BIN=exe,R3_EXPECT_MD5=digest,R3_RESTORE_CONFIG=1,
                R3_STATE_SRC=TMP+"/state-zero.txt", R3_LIBRARY_SRC=TMP+"/stable.txt",
                R3_LOG=TMP+"/"+args.run_id+".log",R3_MEM=TMP+"/"+args.run_id+".csv",
                R3_QA_PRELOG=TMP+"/warmup.log",R3_SAMPLE_INTERVAL="0.25",
                R3_QA_INJECTOR=remote_injector, R3_QA_INJECTOR_MD5=injector,
                R3_SCENE=args.scene, R3_SETTLE=args.settle,R3_TOUCH_FILE="/tmp/qa-touch.sh")
    if args.low_light:
        opts["R3_QA_LOW_LIGHT"] = 1
        if args.dim_bench:
            opts["R3_QA_DIM_BENCH"] = 1
    if not args.no_prof:
        opts["R3_PROF"] = 1
    if args.verbose:
        opts["R3_PROF_VERBOSE"] = 1
    if args.extended:
        opts["R3_QA_EXTENDED"] = 1
        if args.verbose: opts["R3_QA_PROFILE_BOUNDS"] = 1
    if not baseline:
        opts["R3_UX_FRAME"] = args.frame
        if not args.no_probe:
            opts.update(R3_UXPROBE=1,R3_UX_DUMP_AT=9999999)
        if args.scene=="stress":
            opts["R3_UX_STRESS"] = 1
        if args.legacy:
            opts["R3_UX_LEGACY"] = 1
        if args.seek:
            opts["R3_QA_SEEK"] = 1
        if args.heap_back:
            opts["R3_UX_HEAPBACK"] = 1
        if args.tasks:
            opts["R3_UX_TASKS"] = TMP+"/tasks-"+args.run_id+".csv"
        for flag, name in FEATURES.items():
            value = getattr(args, flag.replace("-", "_"))
            if value is not None:
                opts["R3_UX_"+name] = int(value)
    meta = dict(RunId=args.run_id,Version="baseline" if baseline else "candidate",
                Build=build,ExpectedMd5=digest,Scene=args.scene,TimedOut=False,Running=None,
                Started=datetime.now(timezone.utc).isoformat(),Exe=exe,Completed=False)
    if args.check:
        meta["FunctionalCheck"] = args.check
    write_json(path/"run.json",meta)
    (path/"qa.env").write_text("".join(f"export {k}={v}\n" for k,v in opts.items()))
    (path/"invoke.txt").write_text(json.dumps(sys.argv,ensure_ascii=False)+"\n")
    try:
        command = (f"cd {D}; cat /sys/class/graphics/fb0/modes; df -k /usr/data /tmp; "
                   "cat /sys/class/power_supply/battery/status /sys/class/power_supply/battery/capacity; "
                   f"md5sum {exe} {remote_injector} {TMP}/stable.txt {TMP}/state-zero.txt "
                   + " ".join("qa-original/"+k for k in CONFIG)
                   + "; echo brightness=$(cat /sys/class/backlight/backlight_pwm0/brightness)"
                     " max=$(cat /sys/class/backlight/backlight_pwm0/max_brightness)"
                     " sys_server=$(pidof sys_server)")
        pre = device.shell(command)
        (path/"before.txt").write_text(pre+"\n")
        hashes = {f:h for h,f in re.findall(r"^([a-f0-9]{32})\s+(\S+)$",pre,re.M)}
        expected = {exe:digest, remote_injector:injector,TMP+"/stable.txt":CONFIG["library.txt"],
                    TMP+"/state-zero.txt":ZERO,**{"qa-original/"+k:v for k,v in CONFIG.items()}}
        expected["qa-original/library.txt"] = "c69ab32fe49bd2dc0e0faf6174d01b5c"
        if hashes!=expected or "U:480x720p-62" not in pre:
            raise ValueError("build, fixtures, display or injector mismatch")
        if args.low_light:
            power = re.search(r"^brightness=([0-9]+) max=101 sys_server=([0-9]+)$", pre, re.M)
            if not power or int(pre.splitlines()[5]) < 12:
                raise ValueError("inspect power and service before continuing")
        if args.check:
            functional_setup(device,args,path,opts)
            (path/"qa.env").write_text("".join(f"export {k}={v}\n" for k,v in opts.items()))
        for src,name,dest in [(HERE/"run.sh","run.sh","qa-run.sh"), (HERE/"sample.sh","sample.sh","qa-sample.sh"),
                              (args.touch or HERE/"stress20.sh","touch.sh","qa-touch.sh"),
                              (path/"qa.env","qa.env","qa.env")]:
            saved = path/name
            if src != saved:
                saved.write_bytes(src.read_bytes().replace(b"\r\n",b"\n"))
            device.push(saved,"/tmp/"+dest)
            device.shell("sh -n /tmp/"+dest)
        print("START",args.run_id,meta["Started"],flush=True)
        try:
            output = device.call("shell","sh /tmp/qa-run.sh ''; echo __QA_EXIT=$?",timeout=args.timeout)
        except subprocess.TimeoutExpired as exc:
            meta["TimedOut"]=True
            output = (exc.stdout or b"").decode("utf8","replace")
        (path/"run-console.txt").write_text(output)
        print(output[-650:],flush=True)
        pid = device.shell("pidof r3player || :")
        meta["Running"]=pid
        identity = "pid="+pid+"\n"
        if pid.isdecimal():
            identity += "exe="+device.shell(f"readlink /proc/{pid}/exe")+"\n"
            identity += "md5="+device.shell(f"md5sum /proc/{pid}/exe")+"\n"
        (path/"identity.txt").write_text(identity)
        (path/"device-tail.txt").write_text(device.shell("dmesg | grep -Ei 'oom|Killed process|anon-rss|segfault' | tail -10")+"\n")
        artifacts = {opts["R3_LOG"]:"player.log",opts["R3_MEM"]:"memory.csv",D+"/state.txt":"state.txt",
                     D+"/qa-touch-events.log":"touch-events.log", TMP+"/warmup.log":"pre.log"}
        if opts.get("R3_UXPROBE"):
            artifacts[D+"/uxframes.csv"]="uxframes.csv"
        if args.tasks:
            artifacts[opts["R3_UX_TASKS"]]="uxtasks.csv"
        if args.scene=="stress":
            artifacts["/tmp/qa-stress20.csv"]="stress-memory.csv"
        missing = []
        for remote,name in artifacts.items():
            try:
                device.pull(remote,path/name,verify=name not in ("memory.csv","player.log","state.txt"))
                if name!="pre.log" and not (path/name).stat().st_size: missing.append(name)
            except (ValueError,RuntimeError) as e:
                if name!="pre.log": missing.append(name)
                print(e,flush=True)
        if (missing or meta["TimedOut"] or "QA_RUN_DONE" not in output.splitlines()
                or "__QA_EXIT=0" not in output.splitlines() or "QA_ERROR" in output
                or f"instances=1 pids={pid}" not in output.splitlines()
                or f"exe={exe}\nmd5={digest} " not in identity):
            raise RuntimeError(f"run incomplete, missing {missing}, inspect {path}")
        if args.low_light:
            live = device.shell("cat /sys/class/backlight/backlight_pwm0/brightness; pidof sys_server")
            (path/"after-power.txt").write_text(live+"\n")
            if (live.splitlines()!=list(power.groups())
                    or f"QA_LIGHT_ACTIVE={10 if args.dim_bench else 30}" not in output.splitlines()
                    or f"QA_LIGHT_BEFORE={power[1]}" not in output.splitlines()
                    or f"QA_LIGHT_RESTORED={power[1]}" not in output.splitlines()):
                raise RuntimeError("check light restoration and service")
        if args.check:
            collect_shots(device,opts["R3_QA_SHOTS"],path)
        if args.capture:
            # Read the selected buffer only after QA_RUN_DONE and CSV export.
            shot = TMP+"/post-run.raw"
            info = device.shell(f"{TMP}/fb-read {shot}")
            if not capture_ok(info): raise RuntimeError("cannot read active framebuffer")
            (path/"capture.txt").write_text(info+"\n")
            device.pull(shot,path/"final.raw")
            if (path/"final.raw").stat().st_size != PAGE_BYTES:
                raise ValueError("bad capture size")
            subprocess.run([sys.executable,str(ROOT/"tools/fb2png.py"),str(path/"final.raw"),
                            str(path/"final.png")],check=True)
            device.shell("rm -f "+shot)
        meta["Completed"]=True
        # Delete only the current run's temporary outputs after pulls and identity checks.
        device.shell("rm -f "+" ".join(k for k in artifacts if k!=D+"/state.txt"))
    except Exception as exc:
        meta["Failure"]=str(exc)
        raise
    finally:
        meta["Seconds"]=round(time.monotonic()-start,3)
        write_json(path/"run.json",meta)
        item = report(path)
        write_json(path/"interaction.json",item)
        print("END",args.run_id,item["status"],item["errors"][:10],item.get("moving_frames"),
              item.get("interaction",{}).get("input_to_flip"),flush=True)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("run_id")
    ap.add_argument("scene",choices=PLANS)
    ap.add_argument("--serial",required=True)
    ap.add_argument("--root",type=Path,required=True)
    ap.add_argument("--build",default="r95")
    ap.add_argument("--binary",type=Path,default=ROOT/"out/r95/r3player.r95")
    ap.add_argument("--injector",type=Path,default=ROOT/"out/r95/qa-evinj")
    ap.add_argument("--frame",type=int,choices=[0,1],default=1)
    ap.add_argument("--settle",type=int,default=45)
    ap.add_argument("--timeout",type=int,default=720)
    ap.add_argument("--touch",type=Path)
    ap.add_argument("--check",choices=["cue","gestures","keyboard"])
    ap.add_argument("--trace",type=Path)
    for flag in ("low-light","dim-bench","legacy","seek","verbose","no-prof","no-probe","capture","heap-back","tasks","extended"):
        ap.add_argument("--"+flag,action="store_true")
    for flag in FEATURES:
        ap.add_argument("--"+flag,action=argparse.BooleanOptionalAction)
    args=ap.parse_args()
    if args.dim_bench and (not args.low_light or args.settle<6):
        ap.error("--dim-bench requires --low-light and a settle of at least six seconds")
    if args.extended and (args.touch or args.check or args.scene not in ("songs","albums","search","transition")
            or hashlib.md5(args.injector.read_bytes()).hexdigest()!="c9f74f7563814d5d5e95a459f4cd7fac"):
        ap.error("extended run requires the fixed V3 trace and injector")
    if not re.fullmatch(r"[a-zA-Z0-9][\w.-]{0,78}",args.run_id) or not re.fullmatch(r"baseline|r[0-9]{2,3}",args.build):
        ap.error("bad run or build ID")
    if args.seek and args.scene!="transition": ap.error("seek is for transition")
    if args.tasks and (args.build=="baseline" or args.no_prof or args.no_probe or args.check
                       or args.seek or args.verbose or args.scene=="input100"):
        ap.error("task diagnostics require a separate profiled candidate evdev run")
    if args.check:
        required = dict(cue="transition", gestures="songs", keyboard="search")
        if (args.build=="baseline" or args.no_probe or args.touch or args.scene!=required[args.check]
                or (args.check=="gestures" and not args.trace)):
            ap.error("functional check needs its matching scene, candidate, probe and gesture trace if applicable")
        args.touch = HERE/"functional.sh"
    if args.build=="baseline" and (args.legacy or args.seek or args.heap_back or
            any(getattr(args, k.replace("-", "_")) is not None for k in FEATURES)):
        ap.error("unsupported baseline flags")
    if args.settle<1 or args.timeout<=args.settle+14: ap.error("bad timeout or settle")
    run(args)


if __name__ == "__main__":
    main()
