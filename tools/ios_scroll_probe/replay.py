#!/usr/bin/env python3
"""Replay AXe touches in the Scroll Probe's full Simulator viewport."""
import argparse
from collections import Counter
from contextlib import contextmanager
from datetime import datetime
from itertools import groupby
import json
import math
from operator import attrgetter
import os
from pathlib import Path
import re
import secrets
import shlex
import shutil
import signal
import subprocess
import sys
import time

if __package__:
    from . import analyze, report
else:
    import analyze
    import report

HERE = Path(__file__).resolve().parent
PRESETS = {"current": HERE / "sample.json", "mac": HERE / "sample-mac.json"}
DEFAULT = HERE.parents[1] / "target/scroll-probe/runs"
BUNDLE = "org.rechrom.scrollprobe"
MODES = ("ruler", "article", "feed", "heavy")  # CSV source values, in order
IDLE = 6.0
MANUAL = {"takeover": 2, "alternating": 3}


def number(x):
    if type(x) not in (int, float) or not math.isfinite(x):
        raise ValueError(f"expected a finite number, got {x!r}")
    return x


def coordinates(viewport, area, screen_height=None):
    if isinstance(viewport, dict):
        w, h = viewport["width"], viewport["height"]
        left, top = viewport.get("x", 0), viewport.get("y", 0)
    elif len(viewport) == 4:
        left, top, w, h = viewport
    else:
        w, h = viewport
        left = top = 0
    left, top = number(left), number(top)
    if min(map(number, (w, h, area.width, area.height))) <= 0:
        raise ValueError("invalid viewport size")
    if screen_height is None:
        # Fit the content viewport, preserving the 1.20/1.30 diagonal tests.
        sx = sy = min(area.width / w, area.height / h)
        x0 = number(area.x) + (area.width - w * sx) / 2
        y0 = number(area.y) + (area.height - h * sy) / 2
    else:
        # The Mac experiment requested integer points on the full screen.
        sx, sy = area.width / w, number(screen_height) / h

    def point(pair):
        x, y = map(number, pair)
        x, y = x - left, y - top
        if not (0 <= x < w and 0 <= y < h):
            raise ValueError(f"point {pair} outside reference viewport")
        if screen_height is not None:
            return round(x * sx), round(y * sy)
        return round(x0 + x * sx, 6), round(y0 + y * sy, 6)

    return point


def stroke(spec, legacy):
    if isinstance(spec, dict):
        opts = spec.copy()
        duration = opts.pop("duration")
        if "points" in opts:
            points = opts.pop("points")
        elif "path" in opts:
            points = opts.pop("path")
        elif "from" in opts:
            points = [opts.pop("from"), opts.pop("to")]
        else:
            points = [opts.pop("start"), opts.pop("end")]
    else:
        duration, *points = spec
        opts = points.pop().copy() if points and isinstance(points[-1], dict) else {}
        if legacy:
            # Older 'strokes' used deltas from an implicit start.
            dx, dy = zip((0, 0), *points)
            x = 26 if max(dx) else 195
            y = (664 - max(dy) - min(dy)) / 2
            points = [(x + u, y + v) for u, v in zip(dx, dy)]
    if number(duration) <= 0 or len(points) < 2:
        raise ValueError("a stroke needs positive duration and at least two points")
    return duration, points, opts


def commands(spec, point, legacy, *, delta=20, burst=False):
    duration, path, opts = stroke(spec, legacy)
    hold = number(opts.pop("hold", 0))
    count = opts.pop("steps", None)
    second = opts.pop("second", None)
    two = opts.pop("two", False)
    fingers = opts.pop("fingers", 2 if two else 1)
    if fingers not in (1, 2):
        raise ValueError("AXe can swipe with one or two fingers")
    if fingers == 2:
        if second is not None:
            raise ValueError("specify either a second path or a two-finger centerline")
        second = [(x + 20, y) for x, y in path]
        path = [(x - 20, y) for x, y in path]
    if opts or hold < 0:
        raise ValueError(f"unsupported gesture options {opts} or negative hold")
    pairs = list(map(point, path))
    (a, b), (c, d) = pairs[0], pairs[-1]
    if second is not None:
        if len(pairs) != 2 or len(second) != 2 or count is not None or hold or duration > 10:
            raise ValueError("AXe two-finger-swipe requires two straight paths without holds")
        (x, y), (u, v) = map(point, second)
        if (a, b) == (x, y) or (c, d) == (u, v):
            raise ValueError("two-finger-swipe requires distinct contacts")
        yield (f"gesture two-finger-swipe -x {a} -y {b} --x2 {x} --y2 {y} "
               f"--end-x {c} --end-y {d} --end-x2 {u} --end-y2 {v} --duration {duration}")
    elif count is not None or hold:
        # Each down in an ordinary batch moves the same retained contact.
        n = count if count is not None else max(2, round(duration / .018))
        if type(n) is not int or n < 1 or len(pairs) != 2:
            raise ValueError("stepped or held swipes require two points and a positive step count")
        for i in range(n + 1):
            if i:
                yield f"sleep {duration / n:.9f}"
            yield f"touch -x {a+(c-a)*i/n:.6f} -y {b+(d-b)*i/n:.6f} --down"
        if hold:
            yield f"sleep {hold}"
        yield f"touch -x {c} -y {d} --up"
    elif len(pairs) == 2 and (a, b) == (c, d):
        yield f"touch -x {a} -y {b} --down --up --delay {duration}"
    elif len(pairs) == 2:
        delay = " --pre-delay 0 --post-delay 0" if burst else ""
        yield (f"swipe --start-x {a} --start-y {b} --end-x {c} --end-y {d} "
               f"--duration {duration} --delta {delta}{delay}")
    else:
        yield "draw " + " ".join(f"{x},{y}" for x, y in pairs) + f" --duration {duration}"


def compile_case(plan, name, area, *, screen_height=None):
    legacy = "strokes" in plan and "gestures" not in plan
    viewport = plan.get("viewport", [390, 664]) if legacy else plan["viewport"]
    point = coordinates(viewport, area, screen_height)
    mac = screen_height is not None
    delta = max(1, round(10 * (screen_height / viewport[1]))) if mac else 20
    gestures = plan["strokes" if legacy else "gestures"]
    batch, fingers = [], []
    for item in plan["cases"][name]:
        if isinstance(item, dict) and "sleep" in item:
            item = item["sleep"]
        if isinstance(item, (int, float)):
            if number(item) < 0:
                raise ValueError("pause cannot be negative")
            batch.append(f"sleep {item}")
            continue
        spec = gestures[item] if isinstance(item, str) else item
        lines = list(commands(spec, point, legacy, delta=delta, burst=mac and name.startswith("burst")))
        fingers.append(2 if lines[0].startswith("gesture ") else 1)
        batch.extend(lines)
    if not fingers:
        raise ValueError(f"no gestures in {name}")
    return batch, fingers


def steps(plan, name, area, *, screen_height=None):
    yield from compile_case(plan, name, area, screen_height=screen_height)[0]


def execute(out, *argv, timeout=60):
    with (out / "commands.log").open("a") as log:
        print("$", shlex.join(argv), file=log, flush=True)
        result = subprocess.run(argv, text=True, capture_output=True, timeout=timeout)
        log.write(result.stdout + result.stderr)
    if result.returncode:
        reason = result.stderr.strip() or result.stdout.strip()
        raise RuntimeError(f"{shlex.join(argv)} exited {result.returncode} {reason}")
    return result.stdout.strip()


def mac_screen(area, udid, out, axe, legacy):
    if area.height < 580 or area.width > area.height:
        raise ValueError("use an unobscured portrait phone Simulator")
    if legacy:
        # Original AXe legacy route estimated the home-indicator inset.
        return area.y + area.height + 34, []
    displays = json.loads(execute(out, axe, "--output", "json", "displays", "--udid", udid))
    screen = displays["data"]["result"]["activeScreen"]
    if (screen["width"] != area.width or screen["orientation"] != "portrait"
            or number(screen["height"]) < area.y + area.height):
        raise ValueError("probe and active Simulator screen do not match")
    return screen["height"], ["--input-mode", "selected", "--screen-id", str(screen["id"]),
                              "--screen-uuid", screen["uuid"]]


def inject(udid, batch, out, *, axe="axe", route=None):
    if route is not None:
        # Both Mac routes used one inline batch, even for a single swipe.
        steps = [arg for line in batch for arg in ("--step", line)]
        execute(out, axe, "batch", "--udid", udid, *route, *steps)
        return
    # AXe Commands/Gesture.swift and Utilities/Batch/Command+BatchConvertible.swift
    # (cameroncooke/AXe ecbc4f83): coordinate gestures must run standalone.
    groups = groupby(batch, key=lambda step: step.startswith("gesture "))
    for i, (standalone, group) in enumerate(groups):
        lines = list(group)
        if standalone or len(lines) == 1:
            for line in lines:
                if line.startswith("sleep "):
                    time.sleep(float(line.split()[1]))
                else:
                    execute(out, axe, *line.split(), "--udid", udid)
        else:
            script = out / "steps.txt"
            if lines != batch:
                script = out / f"steps-{i+1}.txt"
                script.write_text("\n".join(lines) + "\n")
            execute(out, axe, "batch", "--udid", udid, "--file", str(script))


@contextmanager
def recording(udid, out, enabled):
    if not enabled:
        yield
        return
    video, log = out / "screen.mp4", out / "recording.log"
    with log.open("w") as stream:
        proc = subprocess.Popen(["xcrun", "simctl", "io", udid, "recordVideo",
                                 "--codec=h264", str(video)],
                                stdout=stream, stderr=subprocess.STDOUT, start_new_session=True)
        try:
            deadline = time.monotonic() + 10
            while not video.exists() and "Recording started" not in log.read_text():
                if proc.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError(f"simctl recording failed to start, see {log}")
                time.sleep(.1)
            yield
        finally:
            if proc.poll() is None:
                proc.send_signal(signal.SIGINT)  # simctl finalizes the movie on Ctrl-C
                try:
                    proc.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()
                    raise RuntimeError(f"simctl did not finalize {video}, see {log}")
            elif sys.exc_info()[0] is None:
                raise RuntimeError(f"simctl recording stopped early, see {log}")
        if proc.returncode or not video.is_file() or not video.stat().st_size:
            raise RuntimeError(f"simctl recording failed, see {log}")


def snapshot(src, session):
    """Take one newline-complete prefix. Never export another launch's history."""
    try:
        data = src.read_bytes()
    except FileNotFoundError:
        return b""
    data = data[:data.rfind(b"\n") + 1]
    start = data.rfind(b"\nsession,")
    if start < 0:
        return b""
    header = data[:data.index(b"\n") + 1]
    cols = header.strip().split(b",")
    row = data[start + 1:data.index(b"\n", start + 1)].split(b",")
    if len(row) != len(cols) or row[cols.index(b"sequence")] != str(session).encode():
        return b""
    return header + data[start + 1:]


def ready(events, mode):
    area = next((e for e in reversed(events) if e.event == "ready"), None)
    if area is None:
        return None
    if any(getattr(e, "source", None) != MODES.index(mode)
           for e in events if e.event in ("session", "ready", "bounds")):
        raise ValueError(f"probe did not launch in {mode} mode")
    if any(not math.isfinite(v) or v <= 0 for v in (area.width, area.height, area.scale)):
        raise ValueError("invalid ready viewport")
    clock = "submit" if analyze.submission_only(area) else "presented"
    if any(f.get("y") is not None and f.get(clock, math.inf) <= area.t
           and (not area.sequence or f["seq"] == area.sequence) for f in analyze.flights(events)):
        return area
    return None


def saved(events, expected):
    inputs = [e for e in events if e.event == "input"]
    # After a long pause the next gesture may still be in the writer's buffer.
    if sum(e.phase in (2, 3) for e in inputs) < sum(expected):
        return False
    last = max(max(e.t, e.delivery) for e in inputs)
    return any(e.event == "saved" and e.t >= last + IDLE - 1e-6 for e in events)


def wait_for(src, session, dst, mode, *, expected=None, tail=IDLE, manual=False):
    waiting = expected is None
    marker = b"\nready," if waiting else b"\nsaved,"
    timeout = 30 if waiting else max(tail, IDLE) + (90 if manual else 15)
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        data = snapshot(src, session)
        if marker in data:
            dst.write_bytes(data)
            events = analyze.read(dst)
            area = ready(events, mode)
            if area and waiting:
                return area
            if area and saved(events, expected):
                # The probe may stop writing idle samples at saved. Hold
                # the app and optional video open, then take a fresh prefix.
                if tail > IDLE:
                    time.sleep(tail - IDLE)
                    tail = IDLE
                    continue
                return events
        time.sleep(.15 if waiting else .3)
    reason = ("ready and a decoded frame for this session" if waiting else
              f"{sum(expected)} lifts, saved after 6 s and a {tail:g} s tail")
    raise RuntimeError(f"timed out waiting for {reason} for session {session} in {src}")


def validate_active(group):
    # ProbeWindow admits all downs together, then decrements remaining
    # contacts at each lift. Sample timestamps can interleave UIEvents.
    active = 0
    batch = attrgetter("batch")
    for key, changes in groupby(sorted(group, key=batch), key=batch):
        rows = list(changes)
        active += sum(e.phase == 0 for e in rows)
        lifts = sorted(e.active for e in rows if e.phase == 2)
        remaining = active - len(lifts)
        if (any(e.active != active for e in rows if e.phase < 2)
                or lifts != list(range(remaining, active))):
            raise ValueError(f"incorrect active contact count in batch {key}")
        active = remaining


def validate(events, expected, manual=False):
    # Coalesced 'input' samples drive the sequence. 'contact' is a second
    # observation of each batch's final sample, never another finger.
    groups = list(analyze.touch_sequences(events))
    actual = [sum(e.phase == 0 for e in group) for group in groups]
    if actual != expected:
        raise ValueError(f"expected contacts per gesture {expected}, observed {actual}")

    def key(e):
        return e.gesture, e.batch, e.contact, e.phase, e.active

    # The software recorder had neither UIEvent IDs nor duplicate rows.
    software = bool(groups and getattr(groups[0][0], "software", False))
    if not software:
        samples = Counter(key(e) for e in events if e.event == "input" and e.flags & 1)
        contacts = Counter(key(e) for e in events if e.event == "contact")
        if not samples or samples != contacts:
            raise ValueError("contact records differ from final input samples")
    for group, count in zip(groups, expected):
        if any(e.phase == 3 for e in group):
            raise ValueError("touch cancelled")
        if any(e.gesture != group[0].gesture for e in group):
            raise ValueError("gesture id changed while contacts were active")
        if not software:
            validate_active(group)
        downs = [e for e in group if e.phase == 0]
        ups = [e for e in group if e.phase == 2]
        if manual:
            # Each successor arrives before its predecessor lifts, then
            # continues moving alone. Never infer a handoff from two swipes.
            for i, (down, up) in enumerate(zip(downs, ups)):
                start = ups[i-1].t if i else down.t
                end = downs[i+1].t if i+1 < len(downs) else up.t
                if (down.contact != up.contact or (i and down.t >= start)
                        or not any(e.contact == down.contact and e.phase == 1
                                   and start < e.t < end for e in group)):
                    raise ValueError("expected overlapping contacts with movement after each handoff")
        elif count == 2:
            moving = {e.contact for e in group if e.phase == 1 and e.active == 2
                      and downs[-1].t <= e.t <= ups[0].t}
            if len(moving) != 2:
                raise ValueError("two-finger swipe did not move two active contacts")


def validate_arbitration(events, expected):
    # A private callback may be absent on another simulator. Never count
    # an ungated run as a gated comparison, even if its pixels match.
    phases = ("arbitrationStart", "arbitrationQueued", "arbitrationGrant")
    signals = [e for e in events if e.event in phases]
    if len(signals) != 3 * len(expected):
        raise ValueError("incomplete Gesture gate callbacks for requested arbitration")
    for i in range(0, len(signals), 3):
        group = signals[i:i+3]
        if (tuple(e.event for e in group) != phases or not group[0].sequence
                or any(not e.valid or not (e.flags & 2) or e.sequence != group[0].sequence
                       or e.gesture != group[0].gesture for e in group)):
            raise ValueError("invalid Gesture gate callback order or touch sequence")


def run(args, plan, name, out, mode="ruler"):
    # Launch arguments read via NSUserDefaults can saturate at INT32_MAX.
    # Keep the token in range so a stale session never matches by truncation.
    session = 1 + secrets.randbelow(2**31 - 1)
    manual = name not in plan["cases"]
    preset = getattr(args, "preset", "current")
    axe = getattr(args, "axe", "axe")
    request = dict(case=name, mode=mode, session=session, preset=preset, plan=plan,
                   arbitration=args.arbitration)
    (out / "request.json").write_text(json.dumps(request, indent=2, allow_nan=False) + "\n")

    def sim(*cmd):
        return execute(out, "xcrun", "simctl", *cmd)

    data = Path(sim("get_app_container", args.udid, args.bundle, "data"))
    src, dst = data / "Documents/scroll.csv", out / "scroll.csv"
    sim("launch", "--terminate-running-process", args.udid, args.bundle,
        "-probeSession", str(session), "-mode", mode,
        "-trace", str(int(args.trace)), "-quality", str(int(args.quality)),
        "-arbitration", str(int(args.arbitration)),
        "-rows", "13" if name.startswith("edge") else "384",
        "-load", "1" if name in ("loaded", "blockingLoaded") else "0",
        "-blocking", "1" if name in ("blockingPan", "blockingLoaded") else "0")
    complete = False
    try:
        area = wait_for(src, session, dst, mode)
        screen_height = route = None
        if preset == "mac":
            screen_height, route = mac_screen(area, args.udid, out, axe, args.legacy)
            request.update(screen=[area.width, screen_height], route=route)
            (out / "request.json").write_text(json.dumps(request, indent=2, allow_nan=False) + "\n")
        if manual:
            batch, expected = plan["manual"][name], [MANUAL[name]]
        else:
            batch, expected = compile_case(plan, name, area, screen_height=screen_height)
        (out / "steps.txt").write_text("\n".join(batch) + "\n")
        with recording(args.udid, out, args.record):
            if manual:
                print(f"{name} ({mode}) ready for manual input. Use two independent fingers.",
                      *batch, sep="\n", flush=True)
            else:
                inject(args.udid, batch, out, axe=axe, route=route)
            events = wait_for(src, session, dst, mode, expected=expected, tail=args.tail, manual=manual)
            complete = True
        validate(events, expected, manual)
        if args.arbitration:
            validate_arbitration(events, expected)
        stats, _, _ = analyze.metrics(events)
        print(out, "pixel match (%)", stats.get("pixel_match_pct"), "max error (pt)", stats.get("max_abs_pt"))
    finally:
        if not complete:
            data = snapshot(src, session)
            if data:
                dst.write_bytes(data)
        if dst.exists():
            report.write([dst], out / "report.html")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("udid", nargs="?", help="booted Simulator UDID or optional CSV path with --manual")
    p.add_argument("cases", nargs="+", help="case names, all automated cases, or manual takeover / alternating")
    plans = p.add_mutually_exclusive_group()
    plans.add_argument("--plan", type=Path)
    plans.add_argument("--preset", choices=PRESETS, default="current",
                       help="current content coordinates (default) or Mac full-screen requests")
    p.add_argument("--legacy", action="store_true", help="use the Mac legacy Simulator input route")
    p.add_argument("--axe", default="axe", help="AXe executable")
    p.add_argument("--mode", choices=(*MODES, "all"), default="ruler")
    p.add_argument("--repeat", type=int, default=1)
    p.add_argument("--tail", type=float, default=IDLE,
                   help="minimum seconds to observe after input, always wait for the 6 s saved flush")
    p.add_argument("--record", "--video", "--record-video", action="store_true",
                   help="record screen.mp4 via simctl")
    p.add_argument("--trace", action="store_true", help="request engine timing diagnostics")
    p.add_argument("--arbitration", action=argparse.BooleanOptionalAction, default=True,
                   help="forward and verify the system Gesture gate callbacks (default on)")
    p.add_argument("--quality", action="store_true", help="also sample image quality on the ruler")
    p.add_argument("--manual", action="store_true",
                   help="show takeover or alternating instructions and optionally check an exported CSV")
    p.add_argument("--bundle", default=os.getenv("PROBE_ID", BUNDLE))
    p.add_argument("--out", type=Path, default=DEFAULT)
    args = p.parse_intermixed_args()
    if args.plan:
        args.preset = next((key for key, path in PRESETS.items() if path == args.plan.resolve()), "custom")
    else:
        args.plan = PRESETS[args.preset]
    if args.legacy and args.preset != "mac":
        p.error("--legacy requires the Mac preset")
    if (not re.fullmatch(re.escape(BUNDLE) + r"(?:\.[A-Za-z0-9-]+)*", args.bundle)
            or args.bundle == os.getenv("RECHROM_BUNDLE_ID")):
        p.error("use the dedicated probe bundle under " + BUNDLE)
    if args.repeat < 1 or not math.isfinite(args.tail) or args.tail < 0:
        p.error("--repeat must be positive and --tail must be finite and nonnegative")
    try:
        plan = json.loads(args.plan.read_text())
        cases = list(plan["cases"]) if args.cases == ["all"] else args.cases
        manual = (MANUAL.keys() & plan.get("manual", {}).keys()) - plan["cases"].keys()
        for name in cases:
            if not re.fullmatch(r"[\w.-]+", name) or name not in plan["cases"] and name not in manual:
                p.error(f"invalid case {name!r} in {args.plan}")
        if not cases:
            p.error(f"no cases in {args.plan}")
        if args.manual:
            if len(cases) != 1 or cases[0] not in manual:
                p.error("use --manual [scroll.csv] takeover or --manual [scroll.csv] alternating")
            name = cases[0]
            print(*plan["manual"][name], sep="\n")
            if args.udid:
                events = analyze.read(args.udid)
                expected = [MANUAL[name]]
                validate(events, expected, manual=True)
                if getattr(events[0], "software", False):
                    print("Mac software log has no saved marker. Checking contacts only.")
                elif not saved(events, expected):
                    p.error("no saved marker 6 s after the final input")
                print(f"{args.udid} passed the {name} contact checks")
            return
        if not args.udid:
            p.error("provide the booted Simulator UDID before the case names")
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as exc:
        p.error(str(exc))
    tools = ["xcrun"] if set(cases) <= manual else ["xcrun", args.axe]
    missing = [tool for tool in tools if shutil.which(tool) is None]
    if missing:
        p.error("missing required tools " + ", ".join(missing) + ". Use full Xcode and a recent AXe on macOS.")
    failures = []
    for mode in MODES if args.mode == "all" else [args.mode]:
        for name in cases:
            for i in range(args.repeat):
                prefix = "mac-" if args.preset == "mac" else ""
                out = args.out / f"{prefix}{name}-{mode}-{datetime.now():%Y%m%dT%H%M%S%f}-{i+1}"
                out.mkdir(parents=True)
                try:
                    run(args, plan, name, out, mode)
                except (OSError, RuntimeError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as exc:
                    (out / "error.txt").write_text(str(exc) + "\n")
                    failures.append(out)
                    print(out, exc, file=sys.stderr)
    raise SystemExit(int(bool(failures)))


if __name__ == "__main__":
    main()
