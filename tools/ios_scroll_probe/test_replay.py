"""Synthetic replay checks. No Simulator or real input is involved."""
import csv
from io import StringIO
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

if __package__:
    from . import replay
else:
    import replay


def samples(changes):
    rows = []
    active = set()
    for i, (finger, phase) in enumerate(changes, 1):
        if phase == 0:
            active.add(finger)
        if phase == 2:
            active.remove(finger)
        for event in ("input", "contact"):
            rows.append(SimpleNamespace(event=event, t=1 + i / 100, contact=finger, phase=phase,
                                        active=len(active), flags=1, gesture=1, batch=i))
    return rows


class ReplayTests(unittest.TestCase):
    def setUp(self):
        self.plan = json.loads((replay.HERE / "sample.json").read_text())
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def test_mixed_case_keeps_both_paths_outside_batch(self):
        area = SimpleNamespace(x=7, y=11, width=780, height=1328)
        self.plan["cases"]["mixed"] = ["up", .1, "twoFinger", .1, "down"]
        batch, expected = replay.compile_case(self.plan, "mixed", area)
        self.assertEqual(expected, [1, 2, 1])
        with patch.object(replay, "execute") as execute:
            replay.inject("sim", batch, self.root)
        self.assertEqual([call.args[2] for call in execute.call_args_list], ["batch", "gesture", "batch"])
        argv = execute.call_args_list[1].args[3:]
        self.assertEqual(argv[0], "two-finger-swipe")
        fields = dict(zip(argv[1::2], argv[2::2]))
        self.assertEqual([float(fields[k]) for k in ("-x", "-y", "--x2", "--y2", "--end-x",
                                                      "--end-y", "--end-x2", "--end-y2")],
                         [357, 885, 437, 885, 357, 465, 437, 465])
        self.assertTrue((self.root / "steps-1.txt").read_text().endswith("sleep 0.1\n"))
        self.assertTrue((self.root / "steps-3.txt").read_text().startswith("sleep 0.1\n"))

    def test_mac_catch_uses_selected_screen_and_stationary_press(self):
        plan = json.loads(replay.PRESETS["mac"].read_text())
        area = SimpleNamespace(x=0, y=114, width=402, height=726)
        screen = dict(width=402, height=874, id=4, uuid="display", orientation="portrait")
        info = json.dumps({"data": {"result": {"activeScreen": screen}}})
        with patch.object(replay, "execute", return_value=info) as execute:
            height, route = replay.mac_screen(area, "sim", self.root, "axe", False)
            batch, fingers = replay.compile_case(plan, "catch", area, screen_height=height)
            replay.inject("sim", batch, self.root, route=route)
        self.assertEqual(fingers, [1, 1])
        execute.assert_called_with(
            self.root, "axe", "batch", "--udid", "sim", "--input-mode", "selected",
            "--screen-id", "4", "--screen-uuid", "display",
            "--step", "swipe --start-x 210 --start-y 640 --end-x 210 --end-y 400 --duration 0.16 --delta 10",
            "--step", "sleep 0.05", "--step", "touch -x 210 -y 470 --down --up --delay 0.24")
        current = list(replay.steps(self.plan, "catch", area))
        self.assertEqual(current[1], "sleep 0.16")
        self.assertIn("--duration 0.48 --delta 20", current[2])

    def test_mac_burst_and_crossed_wide_use_independent_axis_scales(self):
        plan = json.loads(replay.PRESETS["mac"].read_text())
        area = SimpleNamespace(x=0, y=100, width=390, height=666)
        height, route = replay.mac_screen(area, "sim", self.root, "axe", True)
        self.assertEqual((height, route), (800, []))
        burst = list(replay.steps(plan, "burstSix", area, screen_height=height))
        swipe = ("swipe --start-x 204 --start-y 586 --end-x 204 --end-y 366 "
                 "--duration 0.16 --delta 9 --pre-delay 0 --post-delay 0")
        self.assertEqual(burst, [swipe, "sleep 0.055"] * 5 + [swipe])
        wide = list(replay.steps(plan, "wide", area, screen_height=height))
        self.assertEqual(wide, [
            "swipe --start-x 335 --start-y 595 --end-x 55 --end-y 412 --duration 0.21 --delta 9",
            "sleep 0.05",
            "swipe --start-x 55 --start-y 595 --end-x 335 --end-y 412 --duration 0.21 --delta 9"])
        self.assertEqual(len(list(replay.steps(self.plan, "wide", area))), 1)

    def test_handoff_requires_solo_motion_and_distinct_overlap(self):
        rows = samples([(1, 0), (1, 1), (2, 0), (1, 2), (2, 1), (2, 2)])
        replay.validate(rows, [2], manual=True)
        with self.assertRaisesRegex(ValueError, "two active contacts"):
            replay.validate(rows, [2])
        with self.assertRaisesRegex(ValueError, "incomplete"):
            replay.validate(rows[:-2], [2], manual=True)
        rows = samples([(1, 0), (1, 1), (2, 0), (1, 2), (2, 2)])
        with self.assertRaisesRegex(ValueError, "handoff"):
            replay.validate(rows, [2], manual=True)

    def test_simultaneous_downs_and_lifts_use_batch_active_counts(self):
        rows = samples([(1, 0), (2, 0), (1, 1), (2, 1), (1, 2), (2, 2)])
        for row in rows:
            row.batch = row.phase + 1
            if row.phase == 0:
                row.active = 2
        replay.validate(rows, [2])
        for row in rows[-2:]:
            row.active = 1
        with self.assertRaisesRegex(ValueError, "active contact count"):
            replay.validate(rows, [2])

    def test_old_save_inside_case_and_unflushed_tail(self):
        rows = [SimpleNamespace(event="input", phase=2, t=1, delivery=1.01),
                SimpleNamespace(event="saved", t=7.01)]
        self.assertFalse(replay.saved(rows, [1, 1]))
        rows.extend([SimpleNamespace(event="input", phase=2, t=9, delivery=9.1),
                     SimpleNamespace(event="saved", t=15)])
        self.assertFalse(replay.saved(rows, [1, 1]))
        rows[-1].t = 15.1
        self.assertTrue(replay.saved(rows, [1, 1]))

    def test_ready_requires_its_own_decoded_presentation(self):
        area = SimpleNamespace(event="ready", sequence=2, t=2, width=390, height=664, scale=3, source=3)
        events = [SimpleNamespace(event="submit", sequence=1, t=1, y=0),
                  SimpleNamespace(event="presented", sequence=1, t=1.1),
                  SimpleNamespace(event="submit", sequence=2, t=1.2, y=float("nan")), area]
        self.assertIsNone(replay.ready(events, "heavy"))
        events.append(SimpleNamespace(event="presented", sequence=2, t=1.3))
        self.assertIsNone(replay.ready(events, "heavy"))
        events[2].y = 0
        self.assertIs(replay.ready(events, "heavy"), area)
        with self.assertRaisesRegex(ValueError, "mode"):
            replay.ready(events, "article")

    def test_simulator_ready_requires_matching_submission(self):
        area = SimpleNamespace(event="ready", sequence=2, t=2, width=390, height=664,
                               scale=3, source=2, simulator=1)
        frame = SimpleNamespace(event="submit", sequence=1, t=1, y=0)
        self.assertIsNone(replay.ready([frame, area], "feed"))
        frame.sequence = 2
        self.assertIs(replay.ready([frame, area], "feed"), area)
        area.simulator = 0
        self.assertIsNone(replay.ready([frame, area], "feed"))

    def test_arbitration_requires_ordered_callbacks_for_the_same_touch(self):
        signals = [SimpleNamespace(event=name, sequence=5, gesture=1, flags=2, valid=True)
                   for name in ("arbitrationStart", "arbitrationQueued", "arbitrationGrant")]
        replay.validate_arbitration(signals, [1])
        for invalid in ([], signals[:2], signals[::-1]):
            with self.assertRaisesRegex(ValueError, "Gesture gate"):
                replay.validate_arbitration(invalid, [1])
        signals[-1].sequence = 4
        with self.assertRaisesRegex(ValueError, "Gesture gate"):
            replay.validate_arbitration(signals, [1])

    def test_arbitration_defaults_on_and_allows_control_runs(self):
        class Launched(Exception):
            pass

        for flags, enabled in (([], True), (["--arbitration"], True), (["--no-arbitration"], False)):
            out = self.root / (flags[0] if flags else "default")
            argv = ["replay.py", "sim", "single", "--out", str(out), *flags]
            with (self.subTest(flags=flags), patch("sys.argv", argv),
                  patch.object(replay.shutil, "which", return_value="tool"),
                  patch.object(replay, "execute", side_effect=[str(self.root), Launched()]) as execute,
                  self.assertRaises(Launched)):
                replay.main()
            launch = execute.call_args.args
            self.assertEqual(launch[launch.index("-arbitration") + 1], str(int(enabled)))
            request = next(out.glob("*/request.json"))
            self.assertIs(json.loads(request.read_text())["arbitration"], enabled)

    def test_capture_only_current_session_through_saved(self):
        src = self.root / "Documents/scroll.csv"
        src.parent.mkdir()
        out = self.root / "run"
        out.mkdir()
        columns = ("event t model sequence contact phase flags x y width height scale target "
                   "duration delivery batch gesture active rc source").split()
        stream = StringIO()
        writer = csv.DictWriter(stream, columns, restval=0, lineterminator="\n")
        writer.writeheader()

        def log(event, t, **kw):
            writer.writerow(dict(event=event, t=t, source=2, **kw))

        log("session", .1, sequence=9)
        log("ready", .2)
        log("saved", .3)
        src.write_text(stream.getvalue())
        self.assertFalse(replay.snapshot(src, 10))

        def simulator(_out, *cmd):
            if cmd[2] == "get_app_container":
                return str(self.root)
            if cmd[2] == "launch":
                self.assertEqual(cmd[cmd.index("-mode") + 1], "feed")
                log("session", .5, sequence=cmd[cmd.index("-probeSession") + 1])
                log("presented", .61, sequence=1)
                log("submit", .60, sequence=1, width=780, height=1432, scale=2)
                log("ready", .65, sequence=1, width=390, height=664, scale=2, target=1000)
                log("frame", .7, sequence=1)
            else:
                self.assertEqual(cmd[0:3], ("axe", "gesture", "two-finger-swipe"))
                for e in samples([(1, 0), (2, 0), (1, 1), (2, 1), (1, 2), (2, 2)]):
                    log(**vars(e), delivery=e.t, y=400 - 10*e.batch)
                log("submit", 1.07, sequence=2, width=780, height=1432, scale=2, y=50)
                log("presented", 1.08, sequence=2)
                log("frame", 1.09, sequence=2, y=50, rc=50)
                log("saved", 7.1)
            src.write_text(stream.getvalue() + "frame,7.")

        args = SimpleNamespace(udid="sim", bundle=replay.BUNDLE, record=False, tail=8,
                               trace=False, quality=False, arbitration=False)
        with patch.object(replay, "execute", side_effect=simulator), patch.object(replay.time, "sleep") as sleep:
            replay.run(args, self.plan, "twoFinger", out, "feed")
        sleep.assert_called_once_with(2)
        csv_text = (out / "scroll.csv").read_text()
        self.assertEqual(csv_text.count("session,"), 1)
        self.assertIn("saved,7.1,", csv_text)
        self.assertTrue(csv_text.endswith("\n"))
        self.assertTrue((out / "report.html").is_file())


if __name__ == "__main__":
    unittest.main()
