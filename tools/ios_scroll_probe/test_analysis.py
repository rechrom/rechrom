"""Synthetic probe cases. Times in these tests are not device measurements."""
import csv
import json
import math
from pathlib import Path
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest

if __package__:
    from . import analyze, export_vectors, verify_burst, verify_dynamics
else:
    import analyze
    import export_vectors
    import verify_burst
    import verify_dynamics


def event(tag, t, **kw):
    return SimpleNamespace(event=tag, t=t, **kw)


def touch(t, phase, batch, finger=1, gesture=1, y=0, flags=1):
    return event("input", t, phase=phase, batch=batch, contact=finger, gesture=gesture,
                 flags=flags, x=10*finger, y=y, delivery=t+.001)


def area():
    return event("ready", .5, width=180, height=720, scale=2, target=5000,
                 rate=.99, source=3, refreshHz=120)


def frame(t, y, rc, seq):
    return event("frame", t, y=y, rc=rc, sequence=seq, flags=0)


def submit(t, y, seq):
    return event("submit", t, y=y, sequence=seq, width=360, height=1544, scale=2)


class AnalysisTests(unittest.TestCase):
    def test_alternating_shows_need_both_sides_of_the_swap_wait(self):
        rows = [event("tick", i*.01, period=.01) for i in range(8)]
        for seq, t, shown in [(1, .002, .031), (2, .012, .041), (3, .033, .061), (4, .043, .071)]:
            rows.extend([event("render", t-.0001, sequence=seq), submit(t, 10*seq, seq),
                         event("gpuComplete", t+.001, sequence=seq),
                         event("presented", shown, sequence=seq)])
        rows.append(event("swapWait", .014, sequence=2))
        frames = {f["seq"]: f for f in analyze.flights(rows)}

        def measure():
            return analyze.presentation_cadence([sorted(rows, key=lambda e: e.t)], frames, 3)

        self.assertEqual(measure()["double_period_with_swap_wait"], 0)
        rows.append(event("swapResume", .032, sequence=1))
        m = measure()
        self.assertEqual(m["longest_alternating_intervals"], 3)
        self.assertEqual(m["double_period_intervals"], 1)
        self.assertEqual(m["double_period_with_swap_wait"], 1)
        self.assertEqual(m["first_double_period_with_swap_wait"], 3)
        rows.append(event("swapPulse", .02, sequence=2))
        self.assertEqual(measure()["double_period_with_swap_wait"], 0)
        rows.pop()
        rows[-1].sequence = 2
        self.assertEqual(measure()["double_period_with_swap_wait"], 0)
        rows[5].period = .02
        self.assertEqual(measure()["double_period_intervals"], 0)
        self.assertEqual(measure()["longest_alternating_intervals"], 0)

    def test_cadence_does_not_join_gestures_or_invent_shows(self):
        groups = [[event("tick", t-.001, period=.01), submit(t, seq, seq),
                   event("presented", t+.002, sequence=seq)]
                  for seq, t in enumerate((1, 1.01, 1.03))]
        frames = {f["seq"]: f for f in analyze.flights(sum(groups, []))}
        self.assertIsNone(analyze.presentation_cadence(groups, frames, 3)["double_period_intervals"])
        rows = [e for e in sum(groups, []) if e.event != "presented"]
        self.assertIsNone(analyze.presentation_cadence([rows], frames, 3)["longest_alternating_intervals"])

    def test_perfect_submissions_can_skip_a_moving_interval(self):
        rows = [event("commit", t, model=t, y=y)
                for t, y in [(1, 0), (2, 43), (3, 107), (4, 107)]]
        rows.append(submit(3, 107, 7))
        metrics = analyze.submission_coverage([rows], 3)
        self.assertEqual(metrics["moving_model_intervals"], 2)
        self.assertEqual(metrics["intervals_without_submit"], 1)
        self.assertEqual(metrics["first_interval_without_submit"], 2)

    def test_simulator_submission_does_not_claim_presentation(self):
        viewport = area()
        rows = [viewport, submit(.6, 0, 1), frame(.7, 0, 0, 1),
                touch(1, 0, 1), frame(1.01, 10, 0, 1), submit(1.02, 10, 2),
                touch(1.03, 2, 2), frame(1.04, 10, 10, 2)]
        for row in rows:
            row.simulator = 1
        run = analyze.analyze_run(rows)
        modes = run["gestures"][0]["modes"]
        self.assertEqual(run["metrics"]["primary_mode"], "submission")
        self.assertFalse(modes["frame"] or modes["presentation"])
        self.assertEqual(modes["submission"][0]["submitted"], 10)
        self.assertIsNone(modes["submission"][0]["presented"])
        self.assertIsNone(run["metrics"]["input_to_presented_ms"])

    def mac_log(self, rows):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "scroll.csv"
            path.write_text("present,0.1,0,1\nready,0.2,402,726,114,3,0.998\nbounds,0.21,29994\n" + rows)
            return analyze.read(path)

    def test_mac_lift_only_pan_and_cached_software_marker(self):
        # Recorded short-flick velocity, with synthetic clocks and offsets.
        rows = self.mac_log("""input,1,1.001,0,210,580,1,0,0,1,1
nativePan,1.002,0,0,0
pan,1.003,0,0,0,0
input,1.062,1.063,3,210,480,1,0,0,1,1
panVelocity,1.064,0,-1709.604908
release,1.065,0,0,1.709604908,849
nativePan,1.066,0,0,0
pan,1.067,0,0,0,0
hostPan,1.068,2,1,0,0,0,0,0,-1709.604908
frame,1.07,1.06,1.077,9,0,1,0,0,0,1
commit,1.071,1.077,1.08,9,0,1
scroll,1.08,10,0,0
present,1.081,10,2
frame,1.087,1.077,1.094,10,10,2,0,0,0,1
commit,1.088,1.094,1.097,10,10,2
""")
        run = analyze.analyze_run(rows)
        stats = run["metrics"]
        self.assertEqual(stats["host_release_velocity_pt_s"]["y"], -1709.604908)
        self.assertEqual(stats["native_release_velocity_pt_ms"]["y"], 1.709604908)
        self.assertEqual((stats["submissions"], stats["presentations"]), (1, 0))
        self.assertIsNone(stats["input_to_presented_ms"])
        self.assertAlmostEqual(stats["input_to_submit_ms"], 81)
        modes = run["gestures"][0]["modes"]
        self.assertEqual([p["px"] for p in modes["frame"]], [None, 0])
        self.assertEqual(modes["commit"][-1]["t"], 1.088)
        self.assertIsNone(modes["commit"][-1]["presented"])
        self.assertEqual(modes["submission"][0]["software_y"], 10)
        self.assertEqual(modes["presentation"], [])
        self.assertFalse(analyze.check_pixels(run, "frame", 0))
        self.assertEqual(verify_dynamics.check(rows)["commit_trajectory_px"]["n"], 1)
        vector = export_vectors.export_vectors(rows)
        self.assertEqual(vector["host_pan_samples"][0]["sampleTime"], 1.062)
        self.assertEqual(vector["units"]["touch"], "surface pt")
        self.assertEqual(vector["expected_uikit_positions"][-1]["t"], 1.094)

    def test_mac_contact_boundaries_are_real_and_count_before_lift(self):
        rows = self.mac_log("""input,1,1.001,0,80,500,1,0,0,1,1
contact,1.1,1.11,0,280,450,1,0,0,2,2
contact,1.2,1.21,3,80,490,1,0,0,2,1
input,1.25,1.27,1,280,440,2,0,0,1,2
input,1.26,1.27,1,280,430,2,0,0,1,2
input,1.3,1.31,4,280,430,1,0,0,1,2
""")
        vector = export_vectors.export_vectors(rows)
        samples = vector["touch_samples"]
        self.assertEqual([e["phase"] for e in samples], [0, 0, 2, 1, 1, 3])
        self.assertEqual([e["active"] for e in samples], [1, 2, 1, 1, 1, 0])
        self.assertEqual((samples[2]["rawPhase"], samples[2]["rawActive"]), (3, 2))
        self.assertEqual(vector["coalesced_batches"][3]["sample_indices"], [3, 4])
        self.assertTrue(analyze.analyze_run(rows)["metrics"]["cancelled"])

    def test_mac_burst_uses_hardware_intervals_and_changed_pan(self):
        # Uneven delivery, uniform motion. The projection uses touch times.
        rows = self.mac_log("""input,1,1.001,0,210,580,1,0,0,1,1
pan,1.002,0,0,0,0
input,1.01,1.011,1,210,560,1,0,0,1,1
pan,1.012,2,0,-10,0
input,1.02,1.024,1,210,550,1,0,0,1,1
pan,1.025,2,0,-20,0
input,1.03,1.031,1,210,540,1,0,0,1,1
pan,1.032,2,0,-30,0
input,1.04,1.046,1,210,530,1,0,0,1,1
pan,1.047,2,0,-40,0
input,1.05,1.057,3,210,530,1,0,0,1,1
panVelocity,1.058,0,-1000
release,1.059,40,0,1,534.505
pan,1.06,0,0,0,0
""")
        stroke, = verify_burst.check(rows)
        self.assertEqual(stroke["distance_y_pt"], 40)
        self.assertAlmostEqual(stroke["pan_error_pt_s"], 0)
        self.assertAlmostEqual(stroke["release_error_pt_s"], 0)
        self.assertEqual(stroke["target_error_px"], 0)

    def test_handoff_separate_strokes_and_replay_prefix(self):
        rows = [event("session", .1, osMajor=18, osMinor=5, simulator=1, refreshHz=0),
                area(), frame(.8, 17, 3, 1), touch(1, 0, 1), touch(1.01, 1, 2, y=3, flags=0),
                touch(1.02, 1, 2, y=4), event("contact", 1.02, contact=1, phase=1),
                touch(1.03, 0, 3, 2), touch(1.04, 2, 4, y=4), touch(1.05, 1, 5, 2, y=9),
                touch(1.06, 2, 6, 2, y=9),
                event("release", 1.07, gesture=1, vx=0, vy=-.88, target=42),
                event("hostPan", 1.08, flags=4, gesture=1, vx=0, vy=850, x=0, y=9),
                frame(1.1, 23, 8, 2), frame(1.2, 23, 8, 2),
                touch(4, 0, 7, gesture=2), touch(4.01, 2, 8, gesture=2),
                frame(4.1, 36, 36, 3), frame(4.2, 36, 36, 3),
                touch(6, 0, 9, gesture=3), touch(6.1, 3, 10, gesture=3)]
        run = analyze.analyze_run(rows)
        a, b, c = run["gestures"]
        self.assertEqual((a["up"], a["end"], b["start"], c["up"]), (1.06, 1.2, 4, 6.1))
        stats = a["metrics"]
        self.assertEqual((stats["input_samples"], stats["input_batches"], stats["max_contacts"]), (7, 6, 2))
        self.assertEqual(stats["path_distance_pt"], 13)
        self.assertEqual(stats["native_release_velocity_pt_ms"]["y"], -.88)
        self.assertEqual(stats["host_release_velocity_pt_s"]["y"], 850)
        self.assertAlmostEqual(run["metrics"]["frame_interval_ms"]["p99"], 100)
        vector = export_vectors.export_vectors(rows, [2])
        self.assertEqual(vector["device"]["refreshHz"], 120)
        self.assertEqual(vector["initial_state"]["offset_pt"], 3)
        self.assertEqual([e["gesture"] for e in vector["touch_samples"]], [1]*7 + [2]*2)
        self.assertEqual(vector["coalesced_batches"][1]["sample_indices"], [1, 2])
        self.assertEqual(vector["expected_uikit_projected_target"][0]["target"], 42)
        self.assertEqual(vector["host_pan_samples"][0]["vy"], 850)
        for e in rows:
            if e.event in ("frame", "release"):
                e.y, e.vy, e.target = 999, 111, -55
        other = export_vectors.export_vectors(rows, [1, 2])
        for key in ("initial_state", "touch_samples", "coalesced_batches",
                    "host_pan_samples", "display_model_times"):
            self.assertEqual(vector[key], other[key])

    def test_change_of_finger_in_one_uievent(self):
        rows = [touch(1, 0, 1), touch(2, 2, 2), touch(2, 0, 2, 2), touch(3, 2, 3, 2)]
        self.assertEqual(list(analyze.touch_sequences(rows)), [rows])
        with self.assertRaisesRegex(ValueError, "incomplete"):
            list(analyze.touch_sequences(rows[:-1]))

    def test_idle_link_uses_measured_input_delivery_for_onset_only(self):
        down = touch(1, 0, 1)
        down.native, down.rc, down.sequence = 5, 5, 1
        rows = [area(), down, touch(1.01, 2, 2), frame(1.03, 7, 7, 2)]
        run = analyze.analyze_run(rows)
        self.assertTrue(analyze.check_pixels(run, "frame", 0))
        self.assertAlmostEqual(run["metrics"]["input_to_rc_observed_ms"], 30)
        self.assertIsNone(run["metrics"]["input_to_presented_ms"])
        self.assertEqual(run["gestures"][0]["modes"]["presentation"], [])
        rows[-1].valid = 0
        self.assertFalse(analyze.check_pixels(analyze.analyze_run(rows), "frame", 0))

    def test_four_clocks_and_diagnostics(self):
        rows = [event("layout", .4, valid=0, y=4900, target=5000), area(),
                submit(.6, 0, 1), event("presented", .7, sequence=1),
                event("commit", .85, model=.8, flags=0, y=0), frame(.9, 0, 0, 1),
                touch(1, 0, 1), touch(1.01, 2, 2), submit(1.02, 9, 2),
                event("gpuComplete", 1.03, duration=.002, sequence=2),
                event("commit", 1.04, model=1.025, flags=2, y=9),
                event("presented", 1.05, sequence=2), frame(1.06, 9, 0, 1),
                frame(1.07, 9, 9, 2), frame(1.08, 9, 9, 2),
                event("quality", 1.1, valid=0, x=.2, y=math.nan, vx=.6, duration=.003),
                event("quality", 1.11, valid=1, sequence=2, x=.4, y=10, vx=.7, duration=.004),
                event("image", 1.12, batchCount=3, active=2, target=9, y=6, vx=.3, vy=.5),
                event("fling", 1.13, vx=0, vy=-780, duration=.008),
                event("anchor", 1.2, valid=1, y=17, target=16),
                event("tileStats", 1.3, x=3), event("traceDropped", 1.4, x=5),
                event("rendererDraw", 1.5, duration=.004)]
        run = analyze.analyze_run(rows)
        json.dumps(run, allow_nan=False)
        modes = run["gestures"][0]["modes"]
        self.assertEqual([p["px"] for p in modes["frame"]], [-18, 0, 0])
        self.assertEqual(modes["commit"][0]["t"], 1.025)
        self.assertEqual(modes["commit"][0]["seq"], 1)
        self.assertEqual(modes["submission"][0]["px"], 18)
        self.assertEqual(modes["presentation"][0]["px"], 0)
        s = run["metrics"]
        self.assertEqual(s["workload"], "heavy")
        self.assertEqual(s["pixel_match_pct"], 50)
        self.assertEqual(s["first_difference_seq"], 1)
        self.assertEqual(s["held_while_native_moved"], 1)
        self.assertEqual(s["gpu_duration_ms"]["p95"], 2)
        self.assertEqual(s["renderer_draw_ms"]["mean"], 4)
        self.assertIsNone(s["raster_task_ms"])
        self.assertEqual(s["trace_dropped"], 5)
        self.assertEqual(s["missing_tiles"]["max"], 3)
        self.assertEqual(s["quality"]["unobservable"], 1)
        self.assertEqual(s["quality"]["anchor_vs_ruler_abs_pt"]["max"], 1)
        self.assertAlmostEqual(s["quality"]["sparse_white_sample_fraction"]["mean"], .3)
        self.assertEqual(s["layout"]["error_pt"], -100)
        self.assertEqual(s["anchor"]["error_pt"], 1)
        self.assertEqual(s["images"]["missing_edges"], 1)
        self.assertEqual(s["images"]["edge_vs_ruler_abs_pt"]["max"], 3)
        self.assertEqual(s["rechrom_release_velocity_pt_s"]["y"], -780)

    def test_exact_cli_fails_gaps_idle_and_individually_rounded_pixel_difference(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)/"scroll.csv"
            for y, rc, baseline, code in [(1, 1, True, 0), (0, 0, True, 1), (1, 1, False, 1),
                                          (.24, .26, True, 1), (1, math.nan, True, 1)]:
                with self.subTest(y=y, rc=rc, baseline=baseline):
                    rows = [area(), touch(1, 0, 1), touch(1.01, 2, 2), frame(1.1, y, rc, 2),
                            frame(1.2, 2, 2, 3) if y else frame(1.2, 0, 0, 2)]
                    if baseline:
                        rows.append(frame(.9, 0, 0, 1))
                    with path.open("w", newline="") as stream:
                        writer = csv.DictWriter(stream, sorted(set().union(*(vars(e) for e in rows))))
                        writer.writeheader()
                        writer.writerows(map(vars, rows))
                    proc = subprocess.run([sys.executable, "-B", analyze.__file__, path, "--require-exact"],
                                          text=True, capture_output=True)
                    self.assertEqual(proc.returncode, code, proc.stderr)
                    self.assertEqual(json.loads(proc.stdout)["passed"], not code)

    def test_recorded_rate_and_burst_reset_after_settling(self):
        rows = [area()]
        projection = -.99 / (1000*math.log(.99))
        for i in range(5):
            start = 1 + .2*i
            rows.extend([touch(start, 0, 2*i+1, gesture=i+1),
                         touch(start+.05, 2, 2*i+2, gesture=i+1),
                         event("nativePan", start+.06, y=-240),
                         event("release", start+.07, y=50, vy=1, target=50+1000*projection)])
            if i == 2:
                rows.append(event("settled", start+.1))
        gains = list(verify_burst.check(rows))
        self.assertEqual([v["expected"] for v in gains], [1]*5)
        self.assertAlmostEqual(gains[-1]["projected"], 1)
        target = rows[-1].target
        y = target + (60-target)*verify_dynamics.decay(10*math.log(.99))
        rows.extend([event("commit", 2.0, flags=2, model=1.99, y=60),
                     event("commit", 2.01, flags=2, model=2.0, y=y)])
        self.assertAlmostEqual(verify_dynamics.check(rows)["ordinary_step_px"]["max"], 0)


if __name__ == "__main__":
    unittest.main()
