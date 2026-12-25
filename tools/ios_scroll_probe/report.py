#!/usr/bin/env python3
"""Build an offline scroll report from one or more CSVs or recording directories."""
import argparse
import json
import math
from pathlib import Path

if __package__:
    from . import analyze
else:
    import analyze


def _legacy_run(events):
    """Expose the original analyzer's single model-time comparison as such."""
    stats, pairs, frames = analyze.metrics(events)
    scale = stats["scale"]
    for p in pairs:
        p["px"] = (None if p["presented"] is None else
                   analyze.pixel(p["presented"], scale) - analyze.pixel(p["native"], scale))
    gesture = dict(start=stats["start"], end=stats["end"],
                   up=max(e.t for e in events if e.event == "input"),
                   modes=dict(frame=[], commit=pairs, submission=[], presentation=[]),
                   metrics=stats)
    return dict(metrics=stats, frames=frames, gestures=[gesture], legacy=True)


def _finite(value):
    """Keep missing readings distinct from zero, including in nested diagnostics."""
    if isinstance(value, float) and not math.isfinite(value):
        return None
    if isinstance(value, int) and abs(value) >= 2**53:
        # Serialize large identifiers losslessly for JavaScript's Map keys.
        return str(value)
    if isinstance(value, dict):
        return {key: _finite(item) for key, item in value.items()}
    if isinstance(value, (list, tuple)):
        return [_finite(item) for item in value]
    return value


def run(path):
    path = Path(path)
    name = path.resolve().parent.name if path.name == "scroll.csv" else path.name
    result = dict(name=name, raw=[], gestures=[], frames=[], metrics={})
    try:
        events = analyze.read(path)
        result["raw"] = [vars(e) for e in events]
        result.update(getattr(analyze, "analyze_run", _legacy_run)(events))
    except (ValueError, OSError) as exc:
        # Keep the raw evidence even when a comparison cannot be made.
        result["error"] = str(exc)
    return _finite(result)


def write(sources, destination):
    sources = list(sources)
    if not sources:
        raise SystemExit("No scroll.csv files")
    template = Path(__file__).with_name("report.html")
    destination = Path(destination)
    if destination.resolve() in {Path(p).resolve() for p in [template, *sources]}:
        raise ValueError("The report destination would overwrite an input or the HTML template")
    before, after = template.read_text(encoding="utf-8").split("/*RUNS*/[]")
    # Keep only one recording in Python memory when comparing many workloads.
    with destination.open("w", encoding="utf-8") as stream:
        stream.write(before + "[")
        for i, path in enumerate(sources):
            if i:
                stream.write(",")
            encoded = json.dumps(run(path), allow_nan=False, separators=(",", ":"))
            # HTML recognizes end tags even inside JSON script blocks.
            stream.write(encoded.replace("<", r"\u003c"))
        stream.write("]" + after)
    print(destination)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inputs", type=Path, nargs="+")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    first = args.inputs[0]
    directory = first if first.is_dir() else first.parent
    write(analyze.paths(args.inputs), args.output or directory / "report.html")
