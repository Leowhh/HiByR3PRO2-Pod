"""Host-only tests. These records never enter a measurement directory."""
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import fb_layout

import matrix_report
import phase_report
import profile_bounds
import variant_report


class AuditTests(unittest.TestCase):
    plan="SCENE songs\nACTION 1 1 songs 240 540 240 250 420 24 40\nTOUCH_DONE\n"
    trace=plan.replace("TOUCH_DONE", "EVINJ down 101 240 540 240 250 420\nEVINJ up 700 101\nTOUCH_DONE")

    def test_trace_requires_completed_matching_pairs(self):
        check=lambda data:matrix_report.trace_check(data,"songs",self.plan)
        self.assertIsNone(check(self.trace))
        for bad in [self.trace.replace("up 700","up 101"),self.trace.replace("540","510",1),
                    self.trace.replace("up 700 101","up 700 102"),self.trace+"EVINJ up 701 101\n",
                    self.trace.replace("TOUCH_DONE",""),self.trace.replace("down 101","up 101")]:
            self.assertIsNotNone(check(bad))

    def test_profile_byte_bounds_exclude_partial_lines_and_in_flight_frame(self):
        log=b"".join(f"frame {i} t={i}ms dur {i}ms flip 4ms sel 1ms dirty=true route=Library\n".encode()
                     for i in range(6))
        marker=f"PROFILE_BYTES 101 115 695 3 {len(log)-4}\n"
        check=lambda data,raw=log:profile_bounds.motion_records(raw,data,"songs",lambda values,p:max(values))
        motion=check(self.trace+marker)
        self.assertEqual(motion["records"],3)
        self.assertEqual((motion["windows"][0]["first"],motion["windows"][0]["last"]),(2,4))
        self.assertEqual(motion["draw"]["max_ms"],4)
        for bad in ("",marker*2,marker.replace("101","100"),marker.replace("695","701"),
                    marker.replace("695 3","695 999999")):
            with self.assertRaises(ValueError):check(self.trace+bad)
        with self.assertRaises(ValueError):check(self.trace+marker,log.replace(b"frame 2",b"frame 0"))
        with self.assertRaises(ValueError):check(self.trace+marker,log.replace(b"Library",b"NowPlaying"))

    def test_home_seek_evidence_keeps_visual_mismatch_separate_from_route(self):
        import struct
        buf=bytearray(480*720*4)
        self.assertFalse(profile_bounds.home_progress(buf)["recognized"])
        for length in [5,235]:
            rail = [0xabffffff]*length + [0x8d91a2 + i%10 for i in range(366-length)]
            struct.pack_into("<366I",buf,(231*480+57)*4,*rail)
            r=profile_bounds.home_progress(buf)
            self.assertTrue(r["recognized"])
            self.assertEqual(r["filled_px"],length)
            self.assertEqual(r["consistent_with_seek"],length==235)
        buf[(231*480+150)*4]=0
        self.assertFalse(profile_bounds.home_progress(buf)["recognized"])
        with self.assertRaises(ValueError):profile_bounds.home_progress(buf[:-1])

    def test_capture_requires_one_page_from_a_valid_offset(self):
        for y in (0,720):
            self.assertTrue(fb_layout.capture_ok(f"FB_CAPTURE y={y} mono_us=432 bytes=1382400\r\n"))
        for y,size in [(1,1382400),(1440,1382400),(0,1382399),(720,2764800)]:
            self.assertFalse(fb_layout.capture_ok(f"FB_CAPTURE y={y} mono_us=432 bytes={size}"))

    def test_xrgb_channels_ignore_padding_and_compare_whole_pixels(self):
        buf=bytearray(480*720*4)
        buf[-12:]=bytes.fromhex("2381f300 2381f3ff 2381f2ff")
        self.assertEqual(fb_layout.rgb_at(buf,479,719),(0xf2,0x81,0x23))
        row=list(fb_layout.visible_pixels(buf,719,720))
        self.assertEqual(len(row),480)
        self.assertEqual(row[-3:],[0xf38123,0xf38123,0xf28123])

    def test_auto_capture_retries_without_reusing_a_stale_file(self):
        import importlib.util
        script=Path(__file__).with_name("qa-auto-collect.py")
        spec=importlib.util.spec_from_file_location("qa_auto_collect",script)
        collect=importlib.util.module_from_spec(spec)
        spec.loader.exec_module(collect)
        frame=bytes.fromhex("0908f2ad")*(480*720)
        stamp="FB_CAPTURE y=720 mono_us=123 bytes=1382400"
        with tempfile.TemporaryDirectory() as tmp, patch.object(collect,"shell",return_value=stamp), \
                patch.object(collect,"adb") as pull, patch.object(collect.subprocess,"run"), \
                patch.object(collect.time,"sleep"):
            local=Path(tmp)/"fb-home.raw"
            local.write_bytes(bytes(len(frame)))
            self.assertIsNone(collect.dump_rgb(tmp,"home",tries=1))
            pull.side_effect=lambda op,src,dst,timeout: Path(dst).write_bytes(frame)
            self.assertEqual(collect.dump_rgb(tmp,"home",tries=1),frame)
            self.assertEqual(local.read_bytes(),frame)
            self.assertTrue(collect.in_library(frame))

    def test_diagnostic_switches_not_accepted_by_a_matrix(self):
        with tempfile.TemporaryDirectory() as tmp:
            d=Path(tmp)
            (d/"qa.env").write_text("export R3_UX_TASKS=/tmp/tasks.csv\n")
            (d/"run.json").write_text("{}")
            (d/"touch.sh").write_text(self.plan)
            r=matrix_report.check(d,"songs","c","r102","a"*32,self.plan,None)
            self.assertIn("wrong mode, fixture, diagnostic switches or settle",r["errors"])
            self.assertIn("incomplete run or unverified single process",r["errors"])

    def test_toggles_are_explicit_not_inferred_from_labels(self):
        mode=variant_report.expected_mode(dict(flags=["--spans","--no-text-limit","--frame-gate"]))
        self.assertEqual((mode["R3_UX_ALBUM_SPANS"],mode["R3_UX_TEXT_LIMIT"],mode["R3_UX_FRAME"]),("1","0","0"))
        self.assertNotIn("R3_UX_SEARCH_MASK",mode)
        with self.assertRaises((KeyError,ValueError)):
            variant_report.expected_mode(dict(flags=["--unknown"]))

    def test_missing_arms_retained_and_two_variable_comparison_rejected(self):
        a=dict(id="base",scene="songs",previous=None,run=1,flags=[])
        b=dict(id="test",scene="songs",previous="base",run=1,flags=["--arcs"],
               flag="--arcs",arm="arcs",phase="songs",metric="draw_p50_us")
        with tempfile.TemporaryDirectory() as tmp:
            audit=lambda:variant_report.audit(Path(tmp),[a,b],"r102","a"*32)
            comp=audit()["comparisons"]["songs/arcs"]
            self.assertEqual(comp["invalid"],[["base","test"]])
            self.assertFalse(comp["valid"])
            b["flags"].append("--spans")
            with self.assertRaises(ValueError):audit()

    def test_attribution_never_removes_a_hold_or_double_counts_drawing(self):
        a=dict(flip_mono_us=5000,group_pending=0,search_pending=0)
        b=dict(seq=8,gesture_id=2,flip_mono_us=69000,input_stage_us=1,actions_us=0,poller_us=0,
               script_us=0,persist_us=0,trim_us=0,scan_us=0,draw_us=6000,present_us=7999,select_us=50000,
               prior_to_loop_us=0,draw_cpu_us=4000,flip_cpu_us=5,first_event_mono_us=55000,
               event_time_valid=1,gesture_phase=3,input_to_flip_return_us=14000,
               lib_sync_us=0,lib_art_poll_us=0,lib_chrome_us=0,lib_list_us=30000,lib_index_us=0,capture_us=0)
        r=phase_report.classify(a,b,"publish")
        self.assertEqual((r["detail"],r["interval_us"],r["residual_us"]),("awaiting_release",64000,0))
        b.update(draw_us=56000,select_us=0)
        r=phase_report.classify(a,b,"publish")
        self.assertEqual((r["detail"],r["residual_us"]),("lib_list_us",0))
        b.update(draw_us=6000)
        self.assertFalse(phase_report.classify(a,b,"publish")["located"])

    def test_pipeline_uses_earliest_event_and_preserves_pan_wait(self):
        row=dict(seq=1,gesture_id=3,gesture_phase=1,input_events=12,event_time_valid=1,
                 input_age_at_read_us=12000,input_to_draw_us=12500,draw_us=9000,draw_cpu_us=8000,
                 first_event_mono_us=5000,pan_start_us=27000,flip_mono_us=37000,
                 present_us=10000,input_to_flip_return_us=32000)
        first=phase_report.input_pipeline(row,"songs")
        self.assertEqual((first["before_read_us"],first["read_to_draw_us"],
                          first["draw_end_to_pan_us"],first["input_to_pan_start_us"]),
                         (12000,500,500,22000))
        self.assertEqual(first["dominant"],"before_read_us")
        stats=phase_report.input_stats([first])
        self.assertEqual(stats["input_to_flip_return_us"]["n"],1)
        self.assertEqual(stats["over_32000"],0)
        for change in (dict(input_events=0),dict(event_time_valid=0),dict(first_event_mono_us=0),
                       dict(input_age_at_read_us=13000),dict(draw_us=20000),
                       dict(present_us=10001),dict(input_to_flip_return_us=21999)):
            with self.subTest(change=change), self.assertRaises(ValueError):
                phase_report.input_pipeline(dict(row,**change),"songs")

    def test_seek_progress_ignores_repeated_target_and_next_contact(self):
        segment=dict(interaction_id=8,round=1,injected_up_us=3000,last_seq=3)
        rows=[dict(gesture_id=8 if n<6 else 9,seq=n,gesture_phase=3 if n==1 else 0,
                   play_pos_frames=v,play_rate=44100,flip_mono_us=n*10000)
              for n,v in enumerate([500,1000,1000,998,1001,1100,1300])]
        stat=phase_report.seek_progress(segment,rows)
        self.assertEqual((stat["after_release_in_window"],stat["advances"]),(2,2))
        self.assertEqual((stat["first_advance_us"],stat["second_advance_us"]),(37000,47000))
        self.assertEqual(stat["minimum_delta_frames"],-2)

    def test_tasks_require_a_separate_run_and_count_missing_results(self):
        with tempfile.TemporaryDirectory() as tmp:
            d=Path(tmp)
            with patch.object(phase_report,"report",return_value=dict(status="thresholds_missed",errors=[])):
                with self.assertRaises(ValueError):phase_report.tasks(d)
            (d/"uxtasks.csv").write_text("start_us,duration_us,result,phase,name,items,bytes\n"
                "11,340,1,worker,cover,1,500\n500,67,0,worker,cover,1,0\n")
            for n in (0, 1):
                counts = dict(records=2, dropped=n)
                check = dict(status="diagnostic_only", errors=[], tasks=counts)
                with patch.object(phase_report,"report",return_value=check):
                    report = phase_report.tasks(d)
                self.assertEqual(report["complete"], n == 0)
                info = report["events"]["worker/cover"]
            self.assertEqual((info["negative_results"],info["bytes_max"],info["durations"]["max_us"]),(1,500,340))


if __name__=="__main__":unittest.main()
