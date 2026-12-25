#!/usr/bin/env python3
"""Check native UIKit decay and resistance hypotheses over measured model intervals."""
import argparse
import json
import math

if __package__:
    from . import analyze
else:
    import analyze

RATE = .998


def rate(area):
    # The legacy schema did not record decelerationRate.
    value = analyze.number(area, "rate", RATE)
    if not 0 < value < 1:
        raise ValueError(f"invalid deceleration rate {value}")
    return value


def decay(x):
    return math.exp(x) if x < -.5 else 1 + x * (1 + x/2)


def advance(y, velocity, limit, r, dt):
    """22G86 hypothesis. Units are points and milliseconds."""
    def travel(factor):
        return velocity * r * (1 - factor)/(1 - r)

    if 0 <= y <= limit:
        free = decay(dt*math.log(r))
        step = travel(free)
        end = y + step
        if 0 <= end <= limit:
            return end, velocity*free
        boundary = min(limit, max(0, end))
        elapsed = dt*(boundary-y)/step
        free = decay(elapsed*math.log(r))
        y += travel(free)
        velocity *= free
        dt -= elapsed
    else:
        boundary = min(limit, max(0, y))
    free = decay(dt*math.log(r))
    pull = decay(-.01005*dt)
    return boundary + (y-boundary+travel(free))*pull, velocity*free*pull


def replay_release(events, clock):
    # Use the delegate's measured starting conditions once. Subsequent
    # positions are predictions. The in-app browser never consumes them.
    area = state = prior = None
    for e in events:
        if e.event in ("bounds", "ready"):
            area, state = e, None
        elif e.event in ("input", "settled", "suspend"):
            state = None
        elif e.event == "release" and area and analyze.number(e, "vy") is not None:
            state = (analyze.pixel(e.y, area.scale)/area.scale, e.vy)
            prior = None
        elif e.event == clock and state is not None:
            if clock == "frame" and not hasattr(e, "rc"):
                continue
            t = analyze.number(e, "model" if clock == "commit" else "display")
            if t is None or t <= 0 or analyze.number(e, "y") is None:
                state = None
                continue
            if prior is None:
                prior = t if clock == "commit" else analyze.number(e, "targetTime", t)
                continue
            dt = (t-prior)*1000
            if dt < 1:
                continue
            prior = t
            state = advance(*state, area.target, rate(area), dt)
            yield abs(analyze.pixel(state[0], area.scale)-analyze.pixel(e.y, area.scale))


def intervals(events):
    area = release = prev = pan = last = edge = None
    for e in events:
        if e.event in ("bounds", "ready"):
            area = e
            release = prev = None
        elif e.event == "input" and e.phase == 0:
            # Only use single-contact pulls starting at a measured resting edge.
            edge = None
            if area and last and not last.flags & 3 and last.y in (0, area.target):
                edge = last.y
            release = prev = pan = None
        elif e.event == "input" and e.phase in (2, 3):
            edge = None
        elif e.event == "nativePan":
            pan = e
        elif e.event == "release":
            release, prev = e, None
        elif e.event in ("drag", "settled"):
            release = prev = None
        elif e.event == "commit" and area and analyze.number(e, "flags") is not None:
            # The Mac log has no dragging/decelerating flags at commit.
            # Its measured model times still drive replay_release above.
            if (analyze.number(e, "model", 0) <= 0 or analyze.number(e, "y") is None or
                    analyze.number(area, "scale", 0) <= 0 or analyze.number(area, "target", 0) <= 0):
                last = prev = None
                continue
            last = e
            if (edge is not None and pan and e.flags & 1 and analyze.number(pan, "y")
                    and area.height > 0):
                direction = -1 if edge == 0 else 1
                pull = -direction * pan.y
                if pull > 0 and (e.y-edge)*direction > 0:
                    expected = edge + direction*area.height*(1-1/(1+.55*pull/area.height))
                    yield "drag_resistance_px", abs(e.y-expected)*area.scale
            if not release or not e.flags & 2:
                prev = None
                continue
            # Advance one actual interval from its measured beginning. A
            # clamped target cannot identify the ordinary decay projection.
            if prev is not None and e.model > prev.model:
                dt = (e.model-prev.model)*1000
                if all(0 < y < area.target for y in (release.target, prev.y, e.y)):
                    predicted = release.target + (prev.y-release.target)*decay(dt*math.log(rate(area)))
                    yield "ordinary_step_px", abs(e.y-predicted)*area.scale
                elif release.vy == 0 and (prev.y < 0 or prev.y > area.target):
                    boundary = 0 if prev.y < 0 else area.target
                    predicted = boundary + (prev.y-boundary)*decay(-.01005*dt)
                    yield "rest_bounce_step_px", abs(e.y-predicted)*area.scale
            prev = e


def check(events, clock="commit"):
    errors = {}
    for name, error in intervals(events):
        errors.setdefault(name, []).append(error)
    predictions = list(replay_release(events, clock))
    if predictions:
        errors[clock+"_trajectory_px"] = predictions
    return {name: {"n": len(v), "max": max(v), "errors": analyze.distribution(v)}
            for name, v in errors.items()}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("inputs", nargs="+")
    p.add_argument("--clock", choices=("frame", "commit"), default="commit")
    p.add_argument("--tolerance-px", type=float)
    args = p.parse_args()
    if args.tolerance_px is not None and not 0 <= args.tolerance_px < math.inf:
        p.error("--tolerance-px must be finite and nonnegative")
    seen = failed = False
    for path in analyze.paths(args.inputs):
        try:
            result = check(analyze.read(path), args.clock)
        except (ValueError, OSError) as exc:
            print(path, exc)
            failed = True
            continue
        print(path, json.dumps(result, allow_nan=False) if result else "no comparable interval")
        seen |= bool(result)
        if args.tolerance_px is not None:
            failed |= any(r["max"] > args.tolerance_px for r in result.values())
    raise SystemExit(int(failed or not seen))


if __name__ == "__main__":
    main()
