#!/usr/bin/env python3
"""Compare vertical flick gain hypotheses with unclamped UIKit delegate projections."""
import argparse
import json
import math

if __package__:
    from . import analyze, verify_dynamics
else:
    import analyze
    import verify_dynamics


def next_gain(count, gain, distance):
    if count < 3:
        return 1.
    return min(16., gain + (1 + (count-3)/2)*min(.9, abs(distance)/240))


def pan_travel(samples, speed):
    # Translation is cumulative. Do not count a repeated reading at
    # release as a slow interval.
    distance, reversal, slow = 0., False, False
    y, t = 0., None
    for e in samples:
        delta = e.y-y
        if not delta:
            continue
        distance += abs(delta)
        # Pan and content move in opposite directions.
        reversal |= delta*speed > 0
        sample = analyze.number(e, "sampleTime", e.t)
        if t is not None:
            slow |= abs(delta) < 130*(sample-t)
        y, t = e.y, sample
    return distance, reversal, slow


def filtered_velocities(samples):
    # The original hardware experiment used the last three intervals.
    # Only uninterrupted, single-finger vertical strokes fit that model.
    points = []
    for e in samples:
        if analyze.number(e, "rebased"):
            points.clear()
        if analyze.number(e, "sampleTime") and analyze.number(e, "y") is not None:
            points.append((e.sampleTime, e.y))
    if len(points) < 4:
        return None, None
    last = points[-4:]
    if any(t <= u or t-u > .08 for (u, _), (t, _) in zip(last, last[1:])):
        return None, None
    a, b, c = [(y-z)/(t-u) for (u, y), (t, z) in zip(last, last[1:])]
    current = .8*b + .2*c
    speed = .75*(.8*a + .2*b) + .25*current
    if abs(speed) < 600 or min(a*speed, b*speed, c*speed) <= 0:
        return None, None
    return current, speed


def check(events):
    count, gain, velocity, last = 0, 1., 0., None
    for g in analyze.split_gestures(events):
        release = next((e for e in reversed(g.rows) if e.event == "release"), None)
        if getattr(g.area, "software", False):
            # The Mac probe sampled the independent recognizer after
            # sendEvent, including resets. Only Changed entered its model.
            pans = updates = [e for e in g.rows if e.event == "pan" and e.phase == 2]
        else:
            pans = [e for e in g.rows if e.event == "nativePan" and release and e.t <= release.t]
            updates = [e for e in g.rows if e.event == "hostPan" and e.phase == 1
                       and analyze.number(e, "hasPan", 0)]
        if (not pans or analyze.number(release, "vy") is None
                or any(analyze.number(e, "y") is None for e in pans)
                or sum(e.phase == 0 for e in g.samples) != 1
                or any(e.phase == 3 for e in g.samples)):
            count, gain, last = 0, 1., None
            continue
        speed = release.vy * 1000  # UIScrollView delegate uses pt/ms.
        current = predicted = None
        if not analyze.number(release, "vx", 0):
            current, predicted = filtered_velocities(updates)
        observed = next((e.vy for e in reversed(g.rows) if e.event == "panVelocity"
                         and analyze.number(e, "vy") is not None), None)
        # When the fast straight-stroke model applies, the native release
        # and projected target are checks only.
        launch = predicted if predicted is not None else speed
        gap = g.start-last if last is not None else None
        distance, reversal, slow = pan_travel(pans, launch)
        if (gap is None or not 0 <= gap <= 1 or launch*velocity <= 0 or abs(launch) < 600
                or reversal or slow):
            count, gain = 0, 1.
        gain = next_gain(count, gain, distance)
        measured = None
        rate = verify_dynamics.rate(g.area)
        target_error = None
        if (abs(speed)>10 and 0 < release.target < g.area.target
                and analyze.number(release, "y") is not None):
            # The delegate target stops at 10 pt/s. The discrete step
            # integrator in verify_dynamics has a different role.
            def travel(v):
                return -(v/1000-math.copysign(.01,v))/math.log(rate)
            measured = (release.target-release.y)/travel(speed)
            if predicted is not None:
                dest = release.y + gain*travel(predicted)
                target_error = analyze.pixel(dest, g.area.scale)-analyze.pixel(release.target, g.area.scale)
        yield dict(gesture=g.index, time=release.t, gap_s=gap, rate=rate, speed_pt_s=speed,
                   translation_y=pans[-1].y, distance_y_pt=distance, reversal=reversal,
                   slow_interval=slow, expected=gain, projected=measured,
                   filtered_velocity_pt_s=predicted, target_error_px=target_error,
                   pan_error_pt_s=current+observed if current is not None and observed is not None else None,
                   release_error_pt_s=analyze.difference(speed, predicted),
                   difference=analyze.difference(gain, measured))
        settled = any(e.event == "settled" and e.t >= release.t for e in g.rows)
        count = count+1 if abs(launch) >= 600 and not settled else 0
        velocity, last = launch, g.up


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("inputs", nargs="+")
    p.add_argument("--tolerance", type=float)
    args = p.parse_args()
    if args.tolerance is not None and not 0 <= args.tolerance < math.inf:
        p.error("--tolerance must be finite and nonnegative")
    seen = failed = False
    for path in analyze.paths(args.inputs):
        try:
            results = list(check(analyze.read(path)))
        except (ValueError, OSError) as exc:
            print(path, exc)
            failed = True
            continue
        if len(results) < 2:
            print(path, "no consecutive releases")
            continue
        print(path, json.dumps(results, allow_nan=False))
        diffs = [abs(r["difference"]) for r in results if r["difference"] is not None]
        seen |= bool(diffs)
        if args.tolerance is not None:
            failed |= any(d > args.tolerance for d in diffs)
    raise SystemExit(int(failed or not seen))


if __name__ == "__main__":
    main()
