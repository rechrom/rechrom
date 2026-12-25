#!/usr/bin/env python3
"""Export a replay prefix and separate UIKit expectations from one scroll.csv."""
import argparse
import json
from pathlib import Path
import sys

if __package__:
    from . import analyze
else:
    import analyze


def fields(e, names):
    return {key: analyze.number(e, key) for key in names.split()}


def export_vectors(events, selected=None):
    """Select one-based gestures. Keep all earlier inputs at their original times."""
    gestures = analyze.split_gestures(events)
    selected = sorted(set(selected)) if selected is not None else list(range(1, len(gestures)+1))
    if not selected or selected[0] < 1 or selected[-1] > len(gestures):
        raise ValueError(f"select gestures between 1 and {len(gestures)}")
    prefix = gestures[:selected[-1]]
    start, end = prefix[0].start, prefix[-1].end
    events = [e for e in events if e.t <= end]
    area = prefix[0].area
    software = getattr(area, "software", False)
    analyze.validate_viewport(events, start, area)
    frames = analyze.flights(events)
    streams = analyze.trajectories(events, frames)
    session = next((e for e in events if e.event == "session"), None)

    # The initial position must come from Rechrom itself. No delegate
    # velocity, target, offset, private pan or scroll-state flags are inputs.
    initial = analyze.previous(streams["submitted" if software else "visible"], start)
    if initial is None:
        initial = analyze.baseline(streams["observed"], prefix[0], "rc")
    vector = dict(
        selected_gestures=selected,
        gestures=[dict(gesture=g.index, start=g.start, up=g.up, end=g.end,
                       selected=g.index in selected) for g in prefix],
        units=dict(time="seconds since scene creation" if software else "monotonic seconds",
                   position="pt", touch="surface pt" if software else "window pt",
                   host_pan_velocity="pt/s", uikit_release_velocity="pt/ms"),
        device=dict(**fields(session, "osMajor osMinor simulator"),
                    refreshHz=analyze.number(area, "refreshHz") or None, scale=area.scale),
        viewport=fields(area, "x y width height scale contentHeight target rate source"),
        initial_state=dict(t=start, offset_pt=initial[1] if initial else None,
                           observed_at=initial[0] if initial else None, velocity_pt_s=None),
        touch_samples=[], coalesced_batches=[], host_pan_samples=[], display_model_times=[],
        expected_uikit_release_velocity=[], expected_uikit_projected_target=[],
        expected_uikit_positions=[], observed_rechrom_positions=[],
    )
    for g in prefix:
        offset = len(vector["touch_samples"])
        for e in g.samples:
            sample = fields(e, "t sampleTime contact phase flags x y batch batchCount active touchType pressure radius")
            if software:
                sample.update(rawPhase=e.rawPhase, rawActive=e.rawActive, rawEvent=e.rawEvent)
            if sample["x"] is None or sample["y"] is None:
                raise ValueError("missing touch position")
            vector["touch_samples"].append(dict(gesture=g.index, delivery=analyze.delivery(e), **sample))
        for group in analyze.batches(g.samples):
            indices = [offset+i for i in group["sample_indices"]]
            vector["coalesced_batches"].append(
                dict(gesture=g.index, batch=group["batch"], sample_indices=indices))
        for e in g.rows:
            if e.event == "hostPan":
                pan = fields(e, "t sampleTime delivery batch contact phase flags x y vx vy "
                             "hasPan recognized rebased released refreshHz")
                if software:
                    pan["releaseStep"] = e.releaseStep
                if pan["hasPan"] == 0:
                    for key in ("delivery", "x", "y", "vx", "vy", "refreshHz"):
                        pan[key] = None
                elif not pan["delivery"]:
                    pan["delivery"] = e.t
                for bit, key in enumerate(("recognized", "rebased", "released")):
                    if pan[key] is None and pan["flags"] is not None:
                        pan[key] = (pan["flags"] >> bit) & 1
                vector["host_pan_samples"].append(dict(gesture=g.index, **pan))
            elif e.event == "release":
                vector["expected_uikit_release_velocity"].append(
                    dict(gesture=g.index, **fields(e, "t vx vy")))
                vector["expected_uikit_projected_target"].append(
                    dict(gesture=g.index, **fields(e, "t target")))

    for e in events:
        if e.event in ("frame", "commit", "tick"):
            kind = "tick" if e.event == "frame" and not hasattr(e, "rc") else e.event
            clocks = fields(e, "t model display targetTime deadline period")
            vector["display_model_times"].append(dict(event=kind, **clocks))
    for name, key in (("link", "frame"), ("commit", "commit")):
        for t, y, flags in streams[name]:
            if t <= end:
                vector["expected_uikit_positions"].append(dict(event=key, t=t, y=y, flags=flags))
    submit = "softwareSubmit" if software else "submit"
    for name, key in (("observed", "frame"), ("submitted", submit), ("visible", "presented")):
        for t, y, seq in streams[name]:
            vector["observed_rechrom_positions"].append(dict(event=key, t=t, y=y, sequence=seq))
    for key in ("expected_uikit_positions", "observed_rechrom_positions"):
        vector[key].sort(key=lambda item: item["t"])
    return vector


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path)
    parser.add_argument("-g", "--gesture", "--gestures", type=int, action="extend", nargs="+",
                        help="one or more one-based gesture numbers, default all")
    parser.add_argument("-o", "--output", type=Path, help="write JSON to this file, default stdout")
    args = parser.parse_args()
    try:
        events = analyze.read(args.input)
        result = export_vectors(events, args.gesture)
        data = json.dumps(result, allow_nan=False, indent=2) + "\n"
        if args.output:
            if args.output.resolve() == args.input.resolve():
                parser.error("output would overwrite the recording")
            args.output.write_text(data)
        else:
            sys.stdout.write(data)
    except (OSError, ValueError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()
