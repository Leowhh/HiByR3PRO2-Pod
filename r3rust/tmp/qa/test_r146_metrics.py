"""Unit tests for r146_metrics.py using temporary synthetic data only."""

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HEADER = (
    "seq,flip_mono_us,flip_ok,gesture_id,gesture_phase,"
    "playing,play_rate,play_pos_frames,route_code"
)
DEFAULT_LOG = (
    "audio: negotiated format=6 rate=192000 channels=2\n"
    "audio: write ok\n"
)


def make_csv(rows, header=HEADER):
    lines = [header]
    lines.extend(",".join(str(value) for value in row) for row in rows)
    return "\n".join(lines) + "\n"


def make_rows(intervals, gesture_id="g1", phase=2, start_seq=1, start_mono=0,
              flip_ok=1, playing=1, play_rate=192000):
    rows = [
        (start_seq, start_mono, flip_ok, gesture_id, phase, playing, play_rate, 0, 0)
    ]
    seq = start_seq
    mono = start_mono
    for delta in intervals:
        seq += 1
        mono += delta
        rows.append(
            (seq, mono, flip_ok, gesture_id, phase, playing, play_rate, 0, 0)
        )
    return rows


class R146MetricsTest(unittest.TestCase):
    SCRIPT = Path(__file__).resolve().with_name("r146_metrics.py")

    def _run(self, csv_text=None, log_text=DEFAULT_LOG, log_exists=True,
             csv_bytes=None):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        base = Path(tmp.name)
        csv_path = base / "frames.csv"
        if csv_bytes is not None:
            csv_path.write_bytes(csv_bytes)
        else:
            csv_path.write_text(csv_text, encoding="utf-8")
        log_path = base / "audio.log"
        if log_exists:
            log_path.write_text(log_text, encoding="utf-8")
        proc = subprocess.run(
            [sys.executable, str(self.SCRIPT), str(csv_path), str(log_path)],
            capture_output=True,
            text=True,
            timeout=60,
        )
        payload = None
        if proc.stdout.strip():
            payload = json.loads(proc.stdout)
        return proc, payload

    def test_pass_basic_per_gesture_and_overall(self):
        proc, data = self._run(make_csv(make_rows([16000, 16000, 16000])))
        self.assertEqual(proc.returncode, 0)
        self.assertEqual(data["status"], "pass")
        self.assertEqual(data["exit_code"], 0)
        self.assertEqual(data["config"]["target_playing"], 1)
        self.assertEqual(data["config"]["target_play_rate"], 192000)
        self.assertEqual(data["frames"]["overall"]["intervals"], 3)
        self.assertEqual(data["frames"]["overall"]["worst_interval_us"], 16000)
        self.assertEqual(data["frames"]["overall"]["worst_interval_seq"], [1, 2])
        self.assertEqual(len(data["frames"]["gestures"]), 1)
        gesture = data["frames"]["gestures"][0]
        self.assertEqual(gesture["gesture_id"], "g1")
        self.assertEqual(gesture["intervals"], 3)
        self.assertEqual(gesture["timeouts_55"], [])
        self.assertEqual(data["fail_reasons"], [])

    def test_summary_catches_lost_xrun_lines(self):
        proc, data = self._run(make_csv(make_rows([16000])),
                               log_text=DEFAULT_LOG + "audio: summary rate=192000 xruns=2\n")
        self.assertEqual(proc.returncode, 1)
        self.assertEqual(data["audio"]["summary_xruns"], 2)

    def test_non_audio_recovery_is_not_an_xrun(self):
        proc, data = self._run(make_csv(make_rows([16000])),
                               log_text=DEFAULT_LOG + "library: recovered cache\n")
        self.assertEqual(proc.returncode, 0)
        self.assertEqual(data["audio"]["recover_unparsed"], 0)

    def test_strict_55hz_boundary(self):
        proc_ok, data_ok = self._run(make_csv(make_rows([18181, 18181])))
        self.assertEqual(proc_ok.returncode, 0)
        self.assertEqual(data_ok["frames"]["overall"]["timeouts_55"], [])

        proc_bad, data_bad = self._run(make_csv(make_rows([18181, 18182])))
        self.assertEqual(proc_bad.returncode, 1)
        self.assertEqual(data_bad["status"], "fail")
        overall = data_bad["frames"]["overall"]
        self.assertEqual(overall["timeout_count_55"], 1)
        self.assertEqual(
            overall["timeouts_55"],
            [{"gesture_id": "g1", "seq": [2, 3], "interval_us": 18182}],
        )
        self.assertEqual(overall["worst_interval_us"], 18182)
        self.assertTrue(data_bad["fail_reasons"])

    def test_fps60_is_auxiliary_only(self):
        proc, data = self._run(make_csv(make_rows([16667, 16667])))
        self.assertEqual(proc.returncode, 0)
        self.assertEqual(data["status"], "pass")
        overall = data["frames"]["overall"]
        self.assertEqual(overall["timeout_count_55"], 0)
        self.assertEqual(len(overall["timeouts_60fps"]), 2)
        self.assertEqual(
            overall["timeouts_60fps"][0],
            {"gesture_id": "g1", "seq": [1, 2], "interval_us": 16667},
        )
        self.assertTrue(any("60fps" in note for note in data["notes"]))

    def test_no_interval_across_gestures(self):
        rows = make_rows([16000], gesture_id="g1")
        rows.extend(
            make_rows([16000], gesture_id="g2", start_seq=3, start_mono=100000)
        )
        proc, data = self._run(make_csv(rows))
        self.assertEqual(proc.returncode, 0)
        overall = data["frames"]["overall"]
        self.assertEqual(overall["intervals"], 2)
        self.assertEqual(overall["timeouts_55"], [])
        self.assertEqual(overall["worst_interval_us"], 16000)
        self.assertEqual(len(data["frames"]["gestures"]), 2)

    def test_non_playing_idle_cancel_wrong_rate_break_chain(self):
        rows = [
            (1, 0, 1, "g1", 2, 1, 192000, 0, 0),
            (2, 16000, 1, "g1", 2, 1, 192000, 0, 0),
            (3, 32000, 1, "g1", 2, 0, 192000, 0, 0),
            (4, 48000, 1, "g1", 2, 1, 192000, 0, 0),
            (5, 64000, 1, "g1", 0, 1, 192000, 0, 0),
            (6, 80000, 1, "g1", 5, 1, 192000, 0, 0),
            (7, 96000, 1, "g1", 2, 1, 48000, 0, 0),
            (8, 112000, 1, "g1", 2, 1, 192000, 0, 0),
        ]
        proc, data = self._run(make_csv(rows))
        self.assertEqual(proc.returncode, 0)
        frames = data["frames"]
        self.assertEqual(frames["overall"]["intervals"], 1)
        self.assertEqual(frames["overall"]["worst_interval_seq"], [1, 2])
        self.assertEqual(frames["excluded_non_playing"], 1)
        self.assertEqual(frames["excluded_idle_or_cancel"], 2)
        self.assertEqual(frames["excluded_wrong_play_rate"], 1)
        self.assertEqual(frames["gestures"][0]["segments"], 3)

    def test_phase_skips_within_gesture_are_joined(self):
        rows = [
            (1, 0, 1, "g1", 1, 1, 192000, 0, 0),
            (2, 16000, 1, "g1", 2, 1, 192000, 0, 0),
            (3, 32000, 1, "g1", 4, 1, 192000, 0, 0),
        ]
        proc, data = self._run(make_csv(rows))
        self.assertEqual(proc.returncode, 0)
        self.assertEqual(data["status"], "pass")
        overall = data["frames"]["overall"]
        self.assertEqual(overall["intervals"], 2)
        self.assertEqual(overall["worst_interval_us"], 16000)

    def test_sequence_break_is_insufficient(self):
        rows = [
            (1, 0, 1, "g1", 2, 1, 192000, 0, 0),
            (2, 16000, 1, "g1", 2, 1, 192000, 0, 0),
            (4, 32000, 1, "g1", 2, 1, 192000, 0, 0),
            (5, 48000, 1, "g1", 2, 1, 192000, 0, 0),
        ]
        proc, data = self._run(make_csv(rows))
        self.assertEqual(proc.returncode, 2)
        self.assertEqual(data["status"], "insufficient_evidence")
        overall = data["frames"]["overall"]
        self.assertEqual(overall["intervals"], 2)
        self.assertEqual(
            overall["seq_breaks"],
            [{"gesture_id": "g1", "prev_seq": 2, "seq": 4, "gap": 1}],
        )
        self.assertTrue(
            any("sequence_break" in r for r in data["insufficient_reasons"])
        )

    def test_clock_regression_is_insufficient(self):
        rows = [
            (1, 16000, 1, "g1", 2, 1, 192000, 0, 0),
            (2, 16000, 1, "g1", 2, 1, 192000, 0, 0),
            (3, 32000, 1, "g1", 2, 1, 192000, 0, 0),
            (4, 48000, 1, "g1", 2, 1, 192000, 0, 0),
        ]
        proc, data = self._run(make_csv(rows))
        self.assertEqual(proc.returncode, 2)
        self.assertEqual(data["status"], "insufficient_evidence")
        gesture = data["frames"]["gestures"][0]
        self.assertEqual(gesture["intervals"], 2)
        self.assertEqual(len(gesture["mono_regressions"]), 1)
        self.assertEqual(gesture["mono_regressions"][0]["delta_us"], 0)
        self.assertEqual(gesture["worst_interval_us"], 16000)
        self.assertTrue(
            any("clock_regression" in r for r in data["insufficient_reasons"])
        )

    def test_failed_flip_reported_and_breaks_chain(self):
        rows = [
            (1, 0, 1, "g1", 2, 1, 192000, 0, 0),
            (2, 16000, 0, "g1", 2, 1, 192000, 0, 0),
            (3, 32000, 1, "g1", 2, 1, 192000, 0, 0),
            (4, 48000, 1, "g1", 2, 1, 192000, 0, 0),
        ]
        proc, data = self._run(make_csv(rows))
        self.assertEqual(proc.returncode, 1)
        self.assertEqual(data["status"], "fail")
        overall = data["frames"]["overall"]
        self.assertEqual(overall["failed_flips"], [{"gesture_id": "g1", "seq": 2}])
        self.assertEqual(overall["intervals"], 1)
        self.assertEqual(overall["worst_interval_seq"], [3, 4])
        self.assertEqual(overall["timeouts_55"], [])

    def test_missing_required_column_is_insufficient(self):
        header = HEADER.replace(",route_code", "")
        proc, data = self._run(make_csv(make_rows([16000]), header=header))
        self.assertEqual(proc.returncode, 2)
        self.assertEqual(data["status"], "insufficient_evidence")
        self.assertIn("route_code", data["frames"]["missing_columns"])
        self.assertTrue(
            any("missing_required_columns" in r for r in data["insufficient_reasons"])
        )

    def test_empty_audio_log_is_insufficient(self):
        proc, data = self._run(make_csv(make_rows([16000])), log_text="")
        self.assertEqual(proc.returncode, 2)
        self.assertEqual(data["status"], "insufficient_evidence")
        self.assertTrue(data["audio"]["empty"])
        self.assertIn("audio_log_empty", data["insufficient_reasons"])

        proc_ws, data_ws = self._run(make_csv(make_rows([16000])), log_text="  \n\n")
        self.assertEqual(proc_ws.returncode, 2)
        self.assertTrue(data_ws["audio"]["empty"])

    def test_missing_audio_evidence_markers_is_insufficient(self):
        proc, data = self._run(
            make_csv(make_rows([16000])), log_text="r146 boot ok\n"
        )
        self.assertEqual(proc.returncode, 2)
        self.assertEqual(data["status"], "insufficient_evidence")
        self.assertFalse(data["audio"]["evidence_ok"])
        self.assertFalse(data["audio"]["negotiated_format6_192000_stereo"])
        self.assertFalse(data["audio"]["write_ok"])
        self.assertIn("audio_evidence_missing", data["insufficient_reasons"])

    def test_no_valid_intervals_is_insufficient(self):
        rows = [
            (1, 0, 1, "g1", 0, 1, 192000, 0, 0),
            (2, 16000, 1, "g1", 5, 1, 192000, 0, 0),
        ]
        proc, data = self._run(make_csv(rows))
        self.assertEqual(proc.returncode, 2)
        self.assertEqual(data["status"], "insufficient_evidence")
        self.assertEqual(data["frames"]["valid_frames"], 0)
        self.assertIn("no_valid_sync_flip_intervals", data["insufficient_reasons"])

    def test_audio_recover_positions_and_no_association(self):
        log = (
            "audio: negotiated format=6 rate=192000 channels=2\n"
            "audio: write ok\n"
            "noise\n"
            "audio: recover err=-32 at=12.500\n"
            "audio: recover err=-32 at=13.000\n"
            "audio: recover err=-1 at=14.000\n"
            "audio: recover err=-32\n"
        )
        proc, data = self._run(make_csv(make_rows([16000])), log_text=log)
        self.assertEqual(proc.returncode, 1)
        self.assertEqual(data["status"], "fail")
        audio = data["audio"]
        self.assertTrue(audio["evidence_ok"])
        self.assertEqual(audio["recover_total"], 3)
        self.assertEqual(audio["err_neg32"], 2)
        self.assertEqual(
            audio["err_neg32_positions"],
            [{"line": 4, "at": "12.500"}, {"line": 5, "at": "13.000"}],
        )
        self.assertEqual(audio["other_errors"], [{"line": 6, "err": -1, "at": "14.000"}])
        self.assertEqual(audio["recover_unparsed"], 1)
        self.assertTrue(audio["association"])
        self.assertTrue(
            any(r.startswith("audio_recover") for r in data["fail_reasons"])
        )
        for gesture in data["frames"]["gestures"]:
            self.assertNotIn("audio", gesture)
            self.assertNotIn("recover", gesture)

    def test_any_recover_fails(self):
        log = (
            "audio: negotiated format=6 rate=192000 channels=2\n"
            "audio: write ok\n"
            "audio: recover err=-1 at=9.000\n"
        )
        proc, data = self._run(make_csv(make_rows([16000])), log_text=log)
        self.assertEqual(proc.returncode, 1)
        self.assertEqual(data["audio"]["err_neg32"], 0)
        self.assertEqual(data["audio"]["other_errors"][0]["err"], -1)
        self.assertTrue(
            any(r.startswith("audio_recover") for r in data["fail_reasons"])
        )

    def test_missing_cell_is_insufficient(self):
        rows = [
            (1, 0, 1, "g1", 2, 1, 192000, 0, 0),
            (2, "", 1, "g1", 2, 1, 192000, 0, 0),
            (3, 32000, 1, "g1", 2, 1, 192000, 0, 0),
        ]
        proc, data = self._run(make_csv(rows))
        self.assertEqual(proc.returncode, 2)
        self.assertEqual(data["status"], "insufficient_evidence")
        missing = data["frames"]["missing_data"]
        self.assertEqual(len(missing), 1)
        self.assertEqual(missing[0]["fields"], ["flip_mono_us"])
        self.assertEqual(
            data["frames"]["gestures"][0]["missing_data"][0]["fields"],
            ["flip_mono_us"],
        )
        self.assertTrue(
            any("missing_cell_values" in r for r in data["insufficient_reasons"])
        )

    def test_extra_columns_and_whitespace_tolerated(self):
        header = (
            " seq , flip_mono_us , flip_ok , gesture_id , gesture_phase , "
            "playing , play_rate , play_pos_frames , route_code , case_tag"
        )
        rows = [
            (" 1 ", " 0 ", " 1 ", " g1 ", " 2 ", " 1 ", " 192000 ", " 0 ", " 0 ", "a"),
            (" 2 ", " 16000 ", " 1 ", " g1 ", " 2 ", " 1 ", " 192000 ", " 0 ", " 0 ", "b"),
        ]
        proc, data = self._run(make_csv(rows, header=header))
        self.assertEqual(proc.returncode, 0)
        self.assertEqual(data["frames"]["rows_total"], 2)
        self.assertEqual(data["frames"]["overall"]["intervals"], 1)
        self.assertEqual(data["frames"]["gestures"][0]["gesture_id"], "g1")

    def test_missing_audio_file_is_insufficient(self):
        proc, data = self._run(make_csv(make_rows([16000])), log_exists=False)
        self.assertEqual(proc.returncode, 2)
        self.assertEqual(data["status"], "insufficient_evidence")
        self.assertIsNotNone(data["audio"]["read_error"])

    def test_invalid_encoding_returns_json_error(self):
        csv_bytes = (
            HEADER.encode("utf-8") + b"\n\xff\xfe,0,1,g1,2,1,192000,0,0\n"
        )
        proc, data = self._run(csv_bytes=csv_bytes)
        self.assertEqual(proc.returncode, 2)
        self.assertEqual(data["status"], "insufficient_evidence")
        self.assertIn("decode", data["frames"]["read_error"])
        self.assertIn("error", data)
        self.assertTrue(data["error"])

    def test_empty_frames_csv_returns_json_error(self):
        proc, data = self._run("")
        self.assertEqual(proc.returncode, 2)
        self.assertEqual(data["status"], "insufficient_evidence")
        self.assertEqual(data["frames"]["read_error"], "empty_frames_csv")
        self.assertEqual(data["error"], "empty_frames_csv")

    def test_no_arguments(self):
        proc = subprocess.run(
            [sys.executable, str(self.SCRIPT)],
            capture_output=True,
            text=True,
            timeout=60,
        )
        self.assertEqual(proc.returncode, 2)
        payload = json.loads(proc.stdout)
        self.assertEqual(payload["status"], "insufficient_evidence")
        self.assertIn("usage", payload["error"])


if __name__ == "__main__":
    unittest.main()
