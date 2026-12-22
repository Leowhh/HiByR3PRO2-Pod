"""Synthetic data tests the analyzer only. No generated rows are device evidence."""
import csv
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

import interaction_report as qa

HERE = Path(__file__).resolve().parent


def plan(scene):
    return subprocess.check_output(["sh", str(HERE/"stress20.sh"), "--plan"],
                                   env=dict(os.environ, R3_SCENE=scene), text=True).splitlines()


class Tests(unittest.TestCase):
    def test_scene_contracts(self):
        for scene, actions in qa.PLANS.items():
            rounds = {"transition":5, "stress":20}.get(scene,1)
            lines = plan(scene)
            self.assertEqual([s.split()[3] for s in lines if s.startswith("ACTION ")],
                             ["unlock"] + actions*rounds)
            self.assertEqual(lines[-2:], [f"ROUND_DONE={rounds}", "TOUCH_DONE"])

    def test_thresholds_are_strict_and_a_long_frame_is_not_idle(self):
        t = 1
        rows = []
        for delta in [0, 16129, 16234, 33000, 50000, 100000]:
            t += delta
            rows.append(dict(flip_mono_us=t, draw_us=1, present_us=0, input_events=0))
        stats = qa.timings([rows])
        self.assertEqual([stats[f"over_{p}"] for p in (16129,16234,33000,50000)], [4,3,2,1])
        self.assertEqual(stats["top20"][0]["interval_us"], 100000)

    def test_sixty_fps_exact_cutoff_and_no_spans_across_pauses(self):
        def frames(count,start,step):
            return [dict(flip_mono_us=start+i*step,draw_us=1,present_us=0,input_events=0)
                    for i in range(count)]
        stats=qa.timings([frames(61,1,16666),frames(61,2_000_000,16667)])
        self.assertEqual(stats["over_16129"],120)
        self.assertEqual(stats["over_16666"],60)
        self.assertEqual(stats["continuous_60_intervals"],
                         dict(n=2,over_one_second=1,max_us=1_000_020))
        stats=qa.timings([frames(60,1,16666),frames(60,2_000_000,16666)])
        self.assertIsNone(stats["continuous_60_intervals"]["max_us"])

    def test_pending_publication_includes_first_ready_and_excludes_idle(self):
        rows = [dict(seq=i, input_events=int(i==0), gesture_phase=3 if i==0 else 0, animating=0,
                     keyboard=0, route_code=1, lib_tab=0, scoped=0, query_dzq=1,
                     search_pending=int(i<2), group_pending=0, view_count=12) for i in range(5)]
        active, first = qa.window("publish", rows, True)
        self.assertEqual((len(active),first), (3,2))
        for row in rows: row["query_dzq"] = 0
        self.assertIsNone(qa.window("publish", rows, True)[1])

    def test_post_seek_progress_requires_same_rate_and_playing(self):
        rows = [dict(playing=1,play_pos_frames=p,play_rate=44100) for p in [50,50,52,54]]
        self.assertEqual(qa.advances(rows),2)
        rows[2]["play_rate"] = 48000
        self.assertEqual(qa.advances(rows),0)
        rows[2].update(play_rate=44100, playing=0)
        self.assertEqual(qa.advances(rows),0)

    def test_seek_must_be_acked_once_and_keep_advancing(self):
        log = ("audio: start rc=0\nqa_seek request id=1 target=10000\n"
               "qa_seek ack id=1 pos=10002 rate=44100 ms=102\n"
               "qa_seek advance id=1 pos=11000\nqa_seek advance id=1 pos=12000\n")
        self.assertFalse(qa.seek_errors(log,1))
        for bad in [log+log, log.replace("ack","timeout"), log.replace("12000","11000"),
                    log.replace("ms=102","ms=1501"), log.replace("10002","30000")]:
            self.assertTrue(qa.seek_errors(bad,1))

    def test_historical_partial_stress_stays_diagnostic(self):
        root = HERE/"../../out/qa-ux-20261214/runs/r94-stress20-final"
        mem = qa.memory(root/"stress-memory.csv")
        self.assertEqual((mem["rss_kb"]["last10_range"],mem["threads"]["last10_range"]), (188,0))
        self.assertEqual(qa.report(root)["status"], "diagnostic")

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def synthetic(self, step=16129, scene="songs"):
        root = self.root
        md5 = "a"*32
        (root/"run.json").write_text(json.dumps(dict(TimedOut=False, ExpectedMd5=md5, Running="123")))
        (root/"identity.txt").write_text(f"pid=123\nexe=/usr/data/r3dev/r3player\nmd5={md5}  /proc/123/exe\n")
        (root/"run-console.txt").write_text("instances=1 pids=123\nQA_RUN_DONE\n" +
            "".join(f"{v}  /usr/data/r3dev/{k}\n" for k,v in qa.CONFIG.items()))
        (root/"qa.env").write_text(f"export R3_UXPROBE=1 R3_SCENE={scene}\n")
        trace, rows = [], []
        now = 100000
        for line in plan(scene):
            trace.append(line)
            if not line.startswith("ACTION "): continue
            _, gid, _, name, *args = line.split()
            x, y, ex, ey, ms, n, hold = map(int,args)
            now += 1000000
            trace.append(f"EVINJ down {now} {x} {y} {ex} {ey} {ms}")
            frames = 108 if name == "input100" else 29 if name == "songs" else 21 if name == "unlock" else 5
            for i in range(frames):
                now += step
                row = dict.fromkeys(qa.REQUIRED | qa.EXTENDED, 0)
                row.update(seq=len(rows), flip_mono_us=now, pan_start_us=now-500, present_us=500,
                           draw_us=1000, flip_ok=1, gesture_id=int(gid), input_events=1,
                           first_event_mono_us=now-8000, input_to_flip_return_us=8000, event_time_valid=1,
                           gesture_phase=3 if i == frames-1 else 2 if i else 1, gesture_moves=min(i,n),
                           touch_x=ex, touch_y=ey, route_code=int(name!="unlock"), view_count=5015,
                           max_scroll_px=500, scroll_px=i*2)
                rows.append(row)
            trace.append(f"EVINJ up {now-5000} {now-frames*step}")
        (root/"touch-events.log").write_text("\n".join(trace)+"\n")
        (root/"player.log").write_text(f"uxframes exported path=x rows={len(rows)} dropped_after_cap=0\n")
        return rows

    def analyze(self, rows):
        with (self.root/"uxframes.csv").open("w", newline="") as f:
            writer = csv.DictWriter(f, fieldnames=sorted(rows[0]))
            writer.writeheader()
            writer.writerows(rows)
        return qa.report(self.root)

    def test_exact_period_and_inter_gesture_pauses(self):
        result = self.analyze(self.synthetic())
        self.assertEqual(result["status"], "single_run_within_thresholds", result["errors"])
        self.assertGreater(result["all_frames"]["over_50000"],0)
        self.assertEqual(result["interaction"]["over_16129"],0)
        self.assertEqual(result["moving_frames"],18*28)
        self.assertEqual(self.analyze(self.synthetic(16234))["status"], "single_run_within_thresholds")
        self.assertEqual(self.analyze(self.synthetic(16666))["status"], "single_run_within_thresholds")
        self.assertEqual(self.analyze(self.synthetic(16667))["status"], "thresholds_missed")

    def test_shortcut_or_partial_evidence_never_qualifies(self):
        for key,bad in [("seq",9999),("flip_ok",0),("event_time_valid",0),("gesture_phase",5),
                        ("read_cap_hits",1),("input_still_readable",-1),("lib_tab",1),
                        ("art_pending",7),("input_to_flip_return_us",1)]:
            rows = self.synthetic()
            rows[32][key] = bad
            self.assertTrue(self.analyze(rows)["errors"],key)
        for name,old,new in [("player.log","cap=0","cap=1"),("identity.txt","aaaa","bbbb"),
                             ("run.json","false","true"),("touch-events.log","ROUND_DONE","LOST"),
                             ("qa.env","R3_UXPROBE=1","R3_DUMP=1 R3_UXPROBE=1")]:
            rows = self.synthetic()
            p = self.root/name
            p.write_text(p.read_text().replace(old,new))
            self.assertTrue(self.analyze(rows)["errors"],name)

    def test_rubber_band_alone_is_not_scroll(self):
        rows = self.synthetic()
        for r in rows: r["scroll_px"] += 500
        result = self.analyze(rows)
        self.assertEqual(result["moving_frames"],0)
        self.assertTrue(result["errors"])

    def test_hundred_moves_must_reach_release(self):
        rows = self.synthetic(scene="input100")
        self.assertEqual(self.analyze(rows)["status"], "functional_checks_only")
        rows[-1]["gesture_moves"] = 99
        self.assertTrue(self.analyze(rows)["errors"])


if __name__ == "__main__":
    unittest.main()
