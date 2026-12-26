#!/usr/bin/env python3
"""Compare UIKit and Rechrom on recorded clocks, without shifting or fitting either trace."""
import argparse
from bisect import bisect_left, bisect_right
from collections import defaultdict
import csv
from dataclasses import dataclass
import json
import math
from pathlib import Path
from statistics import fmean
from types import SimpleNamespace

if __package__:
    from . import mac_csv
else:
    import mac_csv

SOURCES = {0: "ruler", 1: "article", 2: "feed", 3: "heavy"}
MODES = ("frame", "commit", "submission", "presentation")
INTEGER_FIELDS = set("""
    sequence contact phase flags batch batchCount active touchType gesture hasPan
    recognized rebased released osMajor osMinor simulator source valid iosurface
""".split())


def read(path):
    events = []
    with Path(path).open(newline="") as stream:
        reader = csv.DictReader(stream)
        if not {"event", "t"}.issubset(reader.fieldnames or ()):
            stream.seek(0)
            return sorted(mac_csv.read(csv.reader(stream)), key=lambda e: e.t)
        for row in reader:
            if None in row.values():  # A live export may end mid-record.
                continue
            if None in row or "event" not in row or "t" not in row:
                raise ValueError("invalid probe CSV")
            for k, v in row.items():
                if k != "event":
                    if not v:
                        row[k] = math.nan
                    elif k in INTEGER_FIELDS and v.lstrip("-").isdigit():
                        row[k] = int(v)  # Preserve even 64-bit sequence and contact IDs.
                    else:
                        n = float(v)
                        row[k] = int(n) if k in INTEGER_FIELDS and n.is_integer() else n
            if not math.isfinite(row["t"]):
                raise ValueError("invalid event timestamp")
            events.append(SimpleNamespace(**row))
    return sorted(events, key=lambda e: e.t)


def paths(inputs):
    for item in map(Path, inputs):
        if item.is_file():
            yield item
        else:
            yield from sorted(item.rglob("scroll.csv"))


def number(e, field, default=None):
    n = getattr(e, field, None)
    return n if n is not None and math.isfinite(n) else default


def submission_only(event):
    return bool(number(event, "simulator", 0) or number(event, "iosurface", 0))


def distribution(values):
    values = sorted(v for v in values if v is not None and math.isfinite(v))
    if not values:
        return None
    return {f"p{q}": values[math.ceil(len(values) * q / 100) - 1] for q in (50, 95, 99)}


def summary(values):
    values = [v for v in values if v is not None and math.isfinite(v)]
    if not values:
        return None
    return dict(n=len(values), mean=fmean(values), max=max(values), **distribution(values))


def pixel(y, scale):
    # UIKit rounds the fraction above the floor, including at the top edge.
    value = y * scale
    lower = math.floor(value)
    return lower + int(value - lower >= .5)


def previous(series, t):
    index = bisect_right(series, t, key=lambda row: row[0]) - 1
    return series[index] if index >= 0 else None


def window(series, start, end, *, baseline=False):
    left = bisect_left(series, start, key=lambda row: row[0])
    right = bisect_right(series, end, key=lambda row: row[0])
    return series[max(0, left - int(baseline)):right]


def difference(a, b):
    return b - a if a is not None and b is not None else None


def delivery(e):
    t = number(e, "delivery")
    if t is not None and t >= e.t:
        return t
    age = number(e, "duration")
    return e.t + age if age is not None and age >= 0 else None


def flights(events):
    # A callback can beat the CPU scan to the writer. Only these stages
    # share the Display sequence. Never substitute a submission for a show.
    frames = {}
    for e in events:
        assignment = e.event == "unavailable" and number(e, "iosurface", 0)
        if not assignment and e.event not in ("render", "submit", "completed", "gpuComplete", "presented"):
            continue
        seq = number(e, "sequence")
        if seq is None or int(seq) != seq:
            raise ValueError("invalid Metal sequence")
        frame = frames.setdefault(seq, {"seq": int(seq)})
        tag = "completed" if e.event == "gpuComplete" else e.event
        if assignment:
            # RCIOSurface emits this after assigning layer.contents. It gives
            # an upper bound on delivery to the layer, never a display time.
            tag = "assigned"
        if tag in frame:
            raise ValueError(f"duplicate {tag} for sequence {seq}")
        frame[tag] = e.t
        if tag == "submit":
            frame["y"] = number(e, "y") if number(e, "valid", 1) else None
        if e.event == "gpuComplete":
            frame["gpuComplete"] = e.t
            duration = number(e, "duration")
            if duration is not None and duration > 0:
                frame["gpu_duration"] = duration
    return [frames[k] for k in sorted(frames)]


@dataclass
class Gesture:
    index: int
    samples: list
    rows: list
    area: SimpleNamespace
    end: float

    @property
    def start(self):
        return self.samples[0].t

    @property
    def up(self):
        return self.samples[-1].t


def touch_sequences(events):
    """One stroke lasts from zero to one active contact and back to zero."""
    samples, active = [], set()
    for e in events:
        if e.event != "input":
            continue  # 'contact' duplicates the last sample of each changed touch.
        if samples and not active:
            # A UIEvent can both end one touch and begin its replacement.
            # The enumeration order of changed touches is unspecified.
            batch = number(e, "batch")
            same_event = (batch and batch == number(samples[-1], "batch")
                          and number(e, "gesture") == number(samples[-1], "gesture"))
            if not same_event:
                yield samples
                samples = []
        contact = number(e, "contact")
        if contact is None:
            raise ValueError("missing contact identity")
        if e.phase == 0:
            if contact in active:
                raise ValueError("duplicate contact down")
            active.add(contact)
        elif e.phase not in (1, 2, 3) or contact not in active:
            raise ValueError("incomplete touch sequence")
        elif e.phase in (2, 3):
            active.remove(contact)
        samples.append(e)
    if active:
        raise ValueError("incomplete touch sequence")
    if samples:
        yield samples


def split_gestures(events):
    groups = list(touch_sequences(events))
    if not groups:
        raise ValueError("no shared touches or viewport measurements")
    areas = [(e.t, e) for e in events if e.event in ("bounds", "ready")]
    starts = [samples[0].t for samples in groups]
    # Delivery can trail the sample timestamp of the next contact. Preserve
    # explicit gesture ownership for the pan/release records in that case.
    ids = {number(s[0], "gesture"): i for i, s in enumerate(groups)}
    rows = [[] for _ in groups]
    ends = [s[-1].t for s in groups]
    for e in events:
        i = bisect_right(starts, e.t) - 1
        if i >= 0:
            ends[i] = max(ends[i], e.t)
            if e.event == "commit":
                model = number(e, "model", 0)
                if i+1 == len(starts) or model < starts[i+1]:
                    ends[i] = max(ends[i], model)
            if e.event in ("pan", "hostPan", "nativePan", "panVelocity", "release", "contact"):
                gesture = number(e, "gesture")
                if gesture:
                    i = ids.get(gesture, i)
            rows[i].append(e)
    result = []
    for i, samples in enumerate(groups):
        area = previous(areas, starts[i])
        if not area or any(number(area[1], k, 0) <= 0 for k in ("width", "height", "scale", "target")):
            raise ValueError("invalid starting viewport")
        result.append(Gesture(i + 1, samples, rows[i], area[1], ends[i]))
    return result


def batches(samples):
    """Map UIEvents to the original (possibly interleaved) sample indices."""
    grouped = defaultdict(list)
    pending = {}
    for i, e in enumerate(samples):
        batch = number(e, "batch")
        if batch is not None:
            grouped[batch].append(i)
        else:
            # Legacy files mark only the final coalesced sample per touch.
            # Never infer simultaneous UIEvents from nearly equal delivery times.
            key = pending.setdefault(e.contact, ("legacy", i))
            grouped[key].append(i)
            if e.phase != 1 or number(e, "flags", 0) & 1:
                del pending[e.contact]
    return [{"batch": key if isinstance(key, int) else None, "sample_indices": indices}
            for key, indices in grouped.items()]


def host_released(e):
    return bool(number(e, "released", 0) or number(e, "flags", 0) & 4)


def path_length(samples, *, pan=False):
    last = {}
    distance = 0.
    for e in samples:
        key = 0 if pan else e.contact
        x, y = number(e, "x"), number(e, "y")
        if x is None or y is None:
            return None
        if pan and (number(e, "rebased", 0) or number(e, "flags", 0) & 2):
            last.clear()
        a, b = last.get(key, (0, 0) if pan else (x, y))
        distance += math.hypot(x-a, y-b)
        last[key] = (x, y)
        if not pan and e.phase in (2, 3):
            del last[key]
    return distance if samples else None


def input_stats(g):
    def of(tag):
        return [e for e in g.rows if e.event == tag]

    def velocity(e):
        if e is None or number(e, "vy") is None:
            return None
        return dict(x=number(e, "vx"), y=e.vy)

    release = next((e for e in reversed(g.rows) if e.event == "release"), None)
    host = [e for e in of("hostPan") if number(e, "hasPan", 1)]
    released = next((e for e in reversed(host) if host_released(e)), None)
    fling = next(iter(of("fling")), None)
    groups = batches(g.samples)
    active = peak = 0
    for e in g.samples:
        active += (e.phase == 0) - (e.phase in (2, 3))
        peak = max(active, peak)
    return dict(
        input_samples=len(g.samples),
        input_batches=len(groups) if all(b["batch"] is not None for b in groups) else None,
        contacts=sum(e.phase == 0 for e in g.samples), max_contacts=peak,
        cancelled=any(e.phase == 3 for e in g.samples), duration_ms=(g.up-g.start)*1000,
        path_distance_pt=path_length(g.samples), pan_distance_pt=path_length(of("pan"), pan=True),
        native_pan_distance_pt=path_length(of("nativePan"), pan=True),
        host_pan_distance_pt=path_length(host, pan=True),
        native_release_velocity_pt_ms=velocity(release),
        host_release_velocity_pt_s=velocity(released),
        host_release_step_s=number(released, "releaseStep"),
        rechrom_release_velocity_pt_s=velocity(fling),
        rechrom_first_step_s=number(fling, "duration"),
        native_projected_target_pt=number(release, "target"),
        # hostPan carries a recognizer velocity, not a browser fling target.
        host_projected_target_pt=None,
    )


def baseline(series, g, field=None):
    value = previous(series, g.start)
    if field is None or (value and value[1] is not None):
        return value
    # The link may be idle before down. The recorder snapshots both
    # positions at UIEvent delivery, before UIKit handles that event.
    down = g.samples[0]
    t, seq = number(down, "delivery"), number(down, "sequence")
    if t is not None and t >= g.start and seq and number(down, field) is not None:
        return t, getattr(down, field), seq if field == "rc" else None
    return value


def movement(series, start, end, scale, baseline=None):
    baseline = baseline or previous(series, start)
    if baseline is None or baseline[1] is None:
        return []
    value = pixel(baseline[1], scale)
    changes = []
    for t, y, _ in series:
        if max(start, baseline[0]) < t <= end and y is not None and pixel(y, scale) != value:
            value = pixel(y, scale)
            changes.append((t, y))
    return changes


def bounce(series, start, end, limit):
    observed = [(t, y) for t, y, _ in series if start <= t <= end and y is not None]
    if not observed:
        return {"peak_pt": None}
    excursions = [(t, max(-y, y-limit)) for t, y in observed if y < 0 or y > limit]
    if not excursions:
        return {"peak_pt": 0}
    after = next((t for t, y in observed if t > excursions[-1][0] and 0 <= y <= limit), None)
    peak_t, peak = max(excursions, key=lambda p: p[1])
    return {"peak_pt": peak, "peak_time": peak_t, "start": excursions[0][0], "return": after}


def trajectories(events, frames):
    ticks, deliveries, links, commits, observed = [], [], [], [], []
    submitted, visible, scroll, commit_callbacks, commit_bitmaps = [], [], [], [], []
    for e in events:
        if e.event == "input" and delivery(e) is not None:
            deliveries.append((delivery(e), e.t))
            if getattr(e, "software", False):
                scroll.append((e.delivery, number(e, "native"), None))
        elif e.event == "scroll" and getattr(e, "software", False):
            scroll.append((e.t, number(e, "y"), number(e, "flags")))
        elif e.event == "softwareSubmit":
            submitted.append((e.t, number(e, "y"), e.sequence))
        elif e.event == "tick" or (e.event == "frame" and not hasattr(e, "rc")):
            ticks.append((e.t, number(e, "model")))
        elif e.event == "frame":
            y = number(e, "y") if hasattr(e, "y") else number(e, "native")
            links.append((e.t, y, number(e, "flags", 0)))
            rc = number(e, "rc") if number(e, "valid", 1) else None
            # Some outputs show submissions in the label. Keep that separate
            # from the frame clock, which requires a real presentation.
            if not submission_only(e):
                observed.append((e.t, rc, number(e, "sequence") or None))
        elif e.event == "commit" and number(e, "model", 0) > 0:
            commits.append((e.model, number(e, "y"), number(e, "flags")))
            if getattr(e, "software", False):
                # The Mac log paired two readings at callback time. Never
                # backdate the cached software bitmap to UIKit modelTime.
                commit_callbacks.append((e.t, number(e, "y"), None))
                commit_bitmaps.append((e.t, number(e, "rc") if e.valid else None, e.sequence))
    deliveries.sort()
    for f in frames:
        t = f.get("render", f.get("submit"))
        if t is not None:
            tick = previous(ticks, t)
            contact = previous(deliveries, t)
            f["preceding_host_model"] = tick[1] if tick else None
            f["preceding_input_sample"] = contact[1] if contact else None
        for name, stream in (("submit", submitted), ("presented", visible)):
            if name in f:
                stream.append((f[name], f.get("y"), f["seq"]))
    return {name: sorted(rows, key=lambda r: r[0]) for name, rows in (
        ("link", links), ("observed", observed), ("commit", commits),
        ("scroll", scroll), ("commit_callbacks", commit_callbacks), ("commit_bitmaps", commit_bitmaps),
        ("submitted", submitted), ("visible", visible))}


def validate_viewport(events, start, area):
    # The bitmap includes the mobile toolbar. A keyboard resize can change
    # only the browser's viewport even while the reference stays unchanged.
    expected = (round(area.width * area.scale), round((area.height + 52) * area.scale))
    submits = [e for e in events if e.event == "submit"]
    first = bisect_right(submits, start, key=lambda e: e.t)
    for e in submits[max(0, first-1):]:
        if (e.width, e.height) != expected or e.scale != area.scale:
            raise ValueError(f"Metal viewport {e.width}x{e.height}@{e.scale} differs from {expected}@{area.scale}")
    for b in events:
        if b.t > start and b.event in ("bounds", "ready") and (
                b.width, b.height, b.scale, b.target) != (area.width, area.height, area.scale, area.target):
            raise ValueError("viewport changed during recording, analyze fixed-size runs separately")


def pair_samples(native, rc, submitted, g, mode, *, native_clock=False):
    """Hold observations at or before the grid time, including the pre-down baseline."""
    if not native or not rc:
        return []
    scale = g.area.scale
    software = getattr(g.area, "software", False)
    paired = mode == "frame" or (software and mode == "commit")
    pairs = []
    a = baseline(native, g, "native")
    b = baseline(rc, g, "rc" if paired else None)
    prev = None
    stale_seq = None
    native_clock = native_clock or mode in ("frame", "commit")
    grid = native if native_clock else rc
    for index, row in enumerate(grid):
        t = row[0]
        if t < g.start:
            continue
        if prev is None:
            prev = (a[1] if a and a[0] <= t else None,
                    b[1] if b and b[0] <= t else None, b[2] if b and b[0] <= t else None)
        left = row if native_clock else previous(native, t)
        if paired:
            # Keep both values from this callback together, even for ties.
            right = rc[index]
        else:
            right = previous(rc, t) if native_clock else row
        y, flags = left[1:3] if left else (None, None)
        show, observed, seq = right or (None, None, None)
        stamp, cpu, cpu_seq = previous(submitted, t) or (None, None, None)
        changed = [a is not None and b is not None and pixel(a, scale) != pixel(b, scale)
                   for a, b in zip(prev, (y, observed))]
        held = changed[0] and seq is not None and seq == prev[2]
        if software and held:
            # An undecodable frame left the old serial and position intact.
            # A moving reference with no fresh serial is inconclusive.
            stale_seq = seq
        stale = stale_seq is not None and seq == stale_seq
        output = None if stale else observed
        diff = difference(y, output)
        px = pixel(output, scale) - pixel(y, scale) if diff is not None else None
        hint = ""
        if y is None:
            hint = "native offset unavailable"
        elif stale:
            hint = "no fresh decoded software submission"
        elif output is None:
            hint = "marker absent"
        elif px:
            if software:
                hint = "positions differ at software submission" if mode == "submission" else "software offsets differ"
            elif mode != "submission" and cpu is not None and pixel(cpu, scale) == pixel(y, scale):
                hint = "matching submission awaiting display"
            elif mode != "submission" and seq is not None and seq == prev[2]:
                hint = "previous drawable held"
            elif mode == "submission":
                hint = "positions differ at submit"
            else:
                hint = "positions differ at display"
        pair = dict(t=t, native=y, presented=None if software else output, seq=seq, delta=diff, px=px,
                    motion=any(changed), hint=hint, flags=flags, native_time=left and left[0],
                    held=held)
        if software:
            pair["software_y"] = output
        elif mode == "submission" and submission_only(g.area):
            pair.update(submitted=output, presented=None)
        if mode in ("frame", "commit"):
            pair.update(submitted=cpu, submit_time=stamp, submit_seq=cpu_seq,
                        submit_delta=difference(y, cpu),
                        present_time=show if mode == "commit" and not software else None)
        pairs.append(pair)
        prev = (y, observed, seq)
    return pairs


def comparison(pairs, basis):
    motion = [p for p in pairs if p["motion"]]
    valid = [p for p in motion if p["px"] is not None]
    errors = [abs(p["delta"]) for p in valid]
    pixels = [abs(p["px"]) for p in valid]
    first = next((p for p in motion if p["px"] not in (None, 0)), None)
    return dict(
        basis=basis, samples=len(motion), observations=len(pairs),
        unknown_samples=sum(p["px"] is None for p in pairs),
        motion_frames=len(motion), compared_frames=len(valid),
        matching_frames=pixels.count(0), differing_frames=len(valid)-pixels.count(0),
        pixel_match_pct=100*pixels.count(0)/len(valid) if valid else None,
        final_error_pt=pairs[-1]["delta"] if pairs else None,
        final_error_px=pairs[-1]["px"] if pairs else None,
        max_abs_pt=max(errors, default=None), mean_abs_pt=fmean(errors) if errors else None,
        abs_error_pt=distribution(errors), max_abs_px=max(pixels, default=None),
        mean_abs_px=fmean(pixels) if pixels else None, abs_error_px=distribution(pixels),
        first_difference=first, first_difference_seq=first and first["seq"],
        held_while_native_moved=sum(p["held"] for p in pairs),
    )


def observations(streams, g):
    native = streams["commit"] or streams["link"]
    links, observed = streams["link"], streams["observed"]
    submitted, visible = streams["submitted"], streams["visible"]
    ref = "UIKit modelTime" if streams["commit"] else "UIKit display-link callback"
    clocks = {
        "frame": (links, observed),
        "commit": (streams["commit"], visible),
        "submission": (native, submitted),
        "presentation": (native, visible),
    }
    bases = {
        "frame": "UIKit vs last observed drawable at display-link callback",
        "commit": "UIKit modelTime vs last presented drawable at or before that time",
        "submission": f"Metal submission vs last {ref} at or before submission",
        "presentation": f"Metal presentedTime vs last {ref} at or before presentation",
    }
    software = getattr(g.area, "software", False)
    if software:
        clocks["commit"] = streams["commit_callbacks"], streams["commit_bitmaps"]
        if streams["scroll"]:
            clocks["submission"] = streams["scroll"], submitted
            ref = "UIKit scroll or input callback"
        bases.update(frame="UIKit vs last decoded software bitmap at display-link callback",
                     commit="UIKit vs last decoded software bitmap at CA commit callback",
                     submission=f"Accepted software bitmap vs last {ref} at or before submission",
                     presentation="No drawable presentation recorded by the software probe")
    primary = "frame" if links else "commit"
    if submission_only(g.area) and not software:
        primary = "submission"
        backend = "IOSurface" if number(g.area, "iosurface", 0) else "Simulator"
        bases["submission"] = backend + " · submitted pixels (not display) vs last " + ref
    # Preserve the historical submission comparison on the native clock.
    cpu = pair_samples(links or native, submitted, submitted, g, "submission", native_clock=True)
    modes, summaries = {}, {}
    for name, (left, right) in clocks.items():
        pairs = pair_samples(left, right, submitted, g, name)
        modes[name] = pairs
        summaries[name] = comparison(pairs, bases[name] + ", no shift")
        paired = name == "frame" or (software and name == "commit")
        baselines = (baseline(left, g, "native"), baseline(right, g, "rc" if paired else None))
        summaries[name]["complete"] = bool(
            pairs and pairs[-1]["t"] >= g.up and left and left[-1][0] >= g.up
            and all(b and b[0] <= pairs[0]["t"] and b[1] is not None for b in baselines)
            and all(p["seq"] is not None and p["px"] is not None for p in pairs))
    return modes, summaries, primary, cpu


def motion_stats(g, native, visible, submitted):
    start, up, end, scale = g.start, g.up, g.end, g.area.scale
    left = movement(native, start, end, scale, baseline(native, g, "native"))
    right = movement(visible, start, end, scale)
    sent = movement(submitted, start, end, scale)

    def first(changes):
        return (changes[0][0] - start)*1000 if changes else None

    def offset(series, t):
        sample = previous(series, t)
        return sample and sample[1]

    def release_step(series):
        tick = next((t for t, _, _ in native if t > up), None)
        if tick is not None:
            return difference(offset(series, up), offset(series, tick))

    def tail(changes):
        return max(0, (changes[-1][0] - up)*1000) if changes else None

    def inertia(series, changes):
        y = offset(series, up)
        if y is None or not 0 <= y <= g.area.target or not changes:
            return None, None
        # Stop at the first observed edge. No interpolated collision time.
        stop, final = up, y
        for t, z in changes:
            if t > up:
                stop, final = t, min(g.area.target, max(0, z))
                if z != final or z in (0, g.area.target):
                    break
        return (stop-up)*1000, final-y

    na, nb = (bounce(s, start, end, g.area.target) for s in (native, visible))
    a, b = inertia(native, left), inertia(visible, right)
    ra, rb = release_step(native), release_step(visible)
    return dict(
        input_to_native_ms=first(left), input_to_presented_ms=first(right),
        input_to_submit_ms=first(sent), onset_delta_ms=difference(first(left), first(right)),
        release_step_native_pt=ra, release_step_presented_pt=rb, release_step_delta_pt=difference(ra, rb),
        post_release_native_ms=tail(left), post_release_presented_ms=tail(right),
        post_release_delta_ms=difference(tail(left), tail(right)),
        inertia_before_edge_native_ms=a[0], inertia_before_edge_presented_ms=b[0],
        inertia_before_edge_delta_ms=difference(a[0], b[0]),
        inertia_travel_native_pt=a[1], inertia_travel_presented_pt=b[1],
        inertia_travel_delta_pt=difference(a[1], b[1]),
        final_native_pt=offset(native, end), final_presented_pt=offset(visible, end),
        bounce_native=na, bounce_presented=nb, peak_delta_pt=difference(na["peak_pt"], nb["peak_pt"]),
        return_delta_ms=(nb["return"]-na["return"])*1000 if na.get("return") and nb.get("return") else None,
    )


def diagnostics(events):
    """Page observations and browser spans are independent of the position score."""
    by_tag = defaultdict(list)
    for e in events:
        by_tag[e.event].append(e)

    def layout(tag):
        rows = by_tag[tag]
        if not rows:
            return None
        # A finite stamp can fail validation precisely because its height
        # is wrong. Retain that error independently of the acceptance flag.
        last = rows[-1]
        measured = [e for e in rows if number(e, "y") is not None and number(e, "target") is not None]
        return dict(samples=len(rows), invalid=sum(number(e, "valid") != 1 for e in rows),
                    observed_pt=number(last, "y"), expected_pt=number(last, "target"),
                    error_pt=difference(number(last, "target"), number(last, "y")),
                    abs_error_pt=summary(abs(e.y-e.target) for e in measured))

    def durations(tag):
        spans = [e.duration * 1000 for e in by_tag[tag] if number(e, "duration", -1) >= 0]
        return dict(summary(spans), total=sum(spans)) if spans else None

    def fraction(field):
        return summary(getattr(e, field) for e in quality if 0 <= number(e, field, -1) <= 1)

    quality = by_tag["quality"]
    observed = [e for e in quality if number(e, "valid") == 1 and number(e, "y") is not None]
    # Compare independent decodes of the same buffer. Quality is sampled
    # after submission, so timestamp proximity is not a valid join.
    ruler = {e.sequence: e.y for e in by_tag["submit"]
             if number(e, "sequence") is not None and number(e, "y") is not None and number(e, "valid", 1)}
    anchor_errors = [abs(e.y-ruler[e.sequence]) for e in observed if number(e, "sequence") in ruler]
    images = by_tag["image"]
    deltas = [abs(e.y-e.target) for e in images if number(e, "y") is not None
              and number(e, "target") is not None and number(e, "active", 0) > 0]
    tile_counts = [e.x for e in by_tag["tileStats"] if number(e, "x", -1) >= 0]
    dropped = [e.x for e in by_tag["traceDropped"] if number(e, "x", -1) >= 0]
    return dict(
        layout=layout("layout"), anchor=layout("anchor"),
        quality=dict(samples=len(quality), observable=len(observed),
                     unobservable=len(quality)-len(observed),
                     anchor_vs_ruler_abs_pt=summary(anchor_errors),
                     sparse_white_sample_fraction=fraction("x"), edge_contrast=fraction("vx"),
                     measurement_ms=durations("quality")) if quality else None,
        images=dict(samples=len(images),
                    missing_edges=sum(e.batchCount-e.active for e in images),
                    edge_vs_ruler_abs_pt=summary(deltas),
                    text_contrast=summary(number(e, "vx") for e in images),
                    image_contrast=summary(number(e, "vy") for e in images)) if images else None,
        raster_task_ms=durations("rasterTask"), compositor_tick_ms=durations("compositorTick"),
        renderer_draw_ms=durations("rendererDraw"), missing_tiles=summary(tile_counts),
        trace_dropped=sum(dropped) if dropped else None, trace_errors=len(by_tag["traceError"]) or None,
    )


def submission_coverage(groups, scale):
    """Count moving UIKit model intervals, including those with no Metal sample."""
    moved = []
    gaps = []
    for rows in groups:
        commits = sorted((e.model, e.y) for e in rows if e.event == "commit"
                         and number(e, "model", 0) > 0 and number(e, "y") is not None)
        submits = sorted(e.t for e in rows if e.event == "submit")
        for (_, old), (t, y), (end, _) in zip(commits, commits[1:], commits[2:]):
            if end <= t or pixel(old, scale) == pixel(y, scale):
                continue
            moved.append(t)
            if bisect_left(submits, t) == bisect_left(submits, end):
                gaps.append(t)
    return dict(moving_model_intervals=len(moved), intervals_without_submit=len(gaps),
                first_interval_without_submit=gaps[0] if gaps else None)


def presentation_cadence(groups, frames, scale):
    """Check moving shows on their own clock, independently of position accuracy."""
    longest = doubles = held = covered = 0
    first = None
    for rows in groups:
        ticks = [e.t for e in rows if e.event == "tick"]
        periods = [number(e, "period", 0) for e in rows if e.event == "tick"]
        shows = [frames[e.sequence] for e in rows if e.event == "presented"]
        waits = {e.sequence: e.t for e in rows if e.event == "swapWait"}
        resumes = {e.sequence: e.t for e in rows if e.event == "swapResume"}
        pulses = {e.sequence for e in rows if e.event == "swapPulse"}
        last = streak = 0
        for i, (b, c) in enumerate(zip(shows, shows[1:])):
            start, end = b["presented"], c["presented"]
            left, right = bisect_right(ticks, start)-1, bisect_right(ticks, end)-1
            if (left < 0 or periods[left] <= 0 or start-ticks[left] > periods[left]
                    or end-ticks[right] > periods[left] or c["seq"] != b["seq"]+1
                    or b.get("y") is None or c.get("y") is None
                    or pixel(b["y"], scale) == pixel(c["y"], scale)
                    or any(abs(p-periods[left]) > .0005 for p in periods[left:right+1])):
                last = streak = 0
                continue
            covered += 1
            # Allow timestamp noise, never fit the period to the measured gap.
            steps = next((n for n in (1, 2) if abs(end-start-n*periods[left]) <= .0005), 0)
            streak = streak+1 if last and steps and last != steps else int(bool(steps))
            longest = max(longest, streak if streak > 1 else 0)
            last = steps
            if steps != 2:
                continue
            doubles += 1
            if not i:
                continue
            # B's GPU completion deferred the ACK. The earlier drawable A
            # releases it. Require a real intervening tick before A was shown.
            a = shows[i-1]
            resume = resumes.get(a["seq"])
            wait = waits.get(b["seq"])
            if (a["seq"]+1 != b["seq"] or wait is None or resume is None or b["seq"] in pulses
                    or not (a.get("submit", math.inf) <= b.get("submit", -math.inf)
                            <= b.get("gpuComplete", math.inf) <= wait < a["presented"]
                            <= resume <= c.get("render", -math.inf))
                    or bisect_right(ticks, b["submit"]) >= bisect_left(ticks, a["presented"])):
                continue
            held += 1
            if first is None:
                first = c["seq"]
    return dict(longest_alternating_intervals=longest if covered else None,
                double_period_intervals=doubles if covered else None,
                double_period_with_swap_wait=held if covered else None,
                first_double_period_with_swap_wait=first)


def timing(groups, frames, scale, software=False):
    rows = [e for group in groups for e in group]
    active = [frames[e.sequence] for e in rows if e.event == "submit"]
    shows = [e for e in rows if e.event == "presented"]
    ticks = [e for e in rows if e.event == "tick" or (e.event == "frame" and not hasattr(e, "rc"))]
    sweep = []
    for f in active:
        if f.get("completed", -1) >= f["submit"]:
            sweep.extend([(f["submit"], 1), (f["completed"], -1)])
    peak = running = 0
    for _, change in sorted(sweep):
        running += change
        peak = max(peak, running)

    def neighbors(tag):
        # Never span the idle gap between two gesture windows.
        for group in groups:
            observations = [e for e in group if e.event == tag and (tag != "frame" or hasattr(e, "rc"))]
            yield from zip(observations, observations[1:])

    def intervals(tag):
        return distribution((b.t-a.t)*1000 for a, b in neighbors(tag))

    def spans(begin, end):
        return distribution((f[end]-f[begin])*1000 for f in active
                            if begin in f and end in f and f[end] >= f[begin])

    positions = [(frames[a.sequence].get("y"), frames[b.sequence].get("y"))
                 for a, b in neighbors("presented")]
    result = dict(
        **(submission_coverage(groups, scale) if not software else {}),
        **(presentation_cadence(groups, frames, scale) if not software else {}),
        present_interval_ms=intervals("presented"), frame_interval_ms=intervals("frame"),
        render_to_submit_ms=spans("render", "submit"), render_to_present_ms=spans("render", "presented"),
        drawable_acquire_ms=distribution(e.duration*1000 for e in rows
                                         if e.event == "drawable" and number(e, "duration", -1) >= 0),
        swaps_resumed_by_refresh=sum(e.event == "swapPulse" for e in rows),
        submit_to_present_ms=spans("submit", "presented"),
        submit_to_gpu_end_ms=spans("submit", "completed"), gpu_end_to_present_ms=spans("completed", "presented"),
        metal_commit_ms=distribution(e.duration*1000 for e in rows if e.event == "submit"
                                     and number(e, "duration", 0)>0),
        skipped_drawables=sum(e.event=="skipped" for e in rows),
        gpu_duration_ms=distribution(f["gpu_duration"]*1000 for f in active if "gpu_duration" in f),
        input_delivery_ms=distribution((delivery(e)-e.t)*1000 for e in rows
                                       if e.event == "input" and delivery(e) is not None),
        submissions=len(active), presentations=len(shows),
        missing_presentations=sum("presented" not in f for f in active),
        missing_markers=sum(f["y"] is None for f in active),
        repeated_offsets=sum(a is not None and b is not None and pixel(a, scale) == pixel(b, scale)
                             for a, b in positions),
        peak_gpu_inflight=peak if sweep else None, gpu_timing_missing=len(active)-len(sweep)//2,
        main_render_wait_ms=None, dropped_frames=None,  # Neither measured by these events.
        main_tick_ms=distribution(e.duration*1000 for e in ticks if number(e, "duration", -1) >= 0),
    )
    if rows and number(rows[0], "iosurface", 0):
        result.update(presentations=None, missing_presentations=None, skipped_drawables=None,
                      repeated_offsets=None, gpu_timing_missing=None,
                      submit_to_layer_ms=spans("submit", "assigned"),
                      layer_assignments=sum(e.event == "unavailable" for e in rows),
                      discarded_before_delivery=sum(e.event == "skipped" for e in rows))
    if software:
        result.update(submissions=sum(e.event == "softwareSubmit" for e in rows),
                      submit_interval_ms=intervals("softwareSubmit"),
                      missing_markers=None, missing_presentations=None, skipped_drawables=None,
                      repeated_offsets=None, gpu_timing_missing=None)
    return result


def analyze_run(events):
    gestures = split_gestures(events)
    area = gestures[0].area
    software = getattr(area, "software", False)
    validate_viewport(events, gestures[0].start, area)
    frames = flights(events)
    by_seq = {f["seq"]: f for f in frames}
    streams = trajectories(events, frames)
    session = next((e for e in events if e.event == "session"), None)
    source = number(area, "source", number(session, "source"))
    workload = SOURCES.get(source)
    results, all_cpu, active_rows = [], [], []
    for g in gestures:
        part = {name: window(series, g.start, g.end, baseline=True) for name, series in streams.items()}
        modes, summaries, primary, cpu = observations(part, g)
        native = part["link"] or part["commit"]
        motion = motion_stats(g, native, part["visible"], part["submitted"])
        motion["input_to_rc_observed_ms"] = None
        if part["observed"]:
            changes = movement(part["observed"], g.start, g.end, area.scale,
                               baseline(part["observed"], g, "rc"))
            if changes:
                motion["input_to_rc_observed_ms"] = (changes[0][0]-g.start)*1000
        # Continuous recording includes long idle periods. Keep those samples
        # for inspection, but stop interval/repeat metrics after settling.
        stop = max([g.up] + [p["t"] for pairs in modes.values() for p in pairs if p["motion"]]
                   + [e.t for e in g.rows if e.event == "settled"])
        until = next((t for t, _, _ in native if t > stop), g.end)
        rows = [e for e in g.rows if e.t <= until]
        active_rows.append(rows)
        all_cpu.extend(cpu)
        cpu_stats = comparison(cpu, "UIKit sample vs last submission, no shift")
        cpu_stats["input_to_submit_ms"] = motion["input_to_submit_ms"]
        stats = dict(summaries[primary], start=g.start, up=g.up, end=g.end, scale=area.scale,
                     limit_pt=area.target, source=source, workload=workload, primary_mode=primary,
                     software=software,
                     modes=summaries, submission_comparison=cpu_stats,
                     **input_stats(g), **motion, **timing([rows], by_seq, area.scale, software),
                     **diagnostics(g.rows))
        results.append(dict(index=g.index, start=g.start, up=g.up, end=g.end, metrics=stats, modes=modes))

    stats = dict(results[0]["metrics"])
    primary = stats["primary_mode"]
    if len(results) > 1:
        last = results[-1]["metrics"]
        stats["modes"] = {
            name: comparison([p for r in results for p in r["modes"][name]], m["basis"])
            for name, m in stats["modes"].items()
        }
        for name, m in stats["modes"].items():
            m["complete"] = all(r["metrics"]["modes"][name]["complete"] for r in results)
        stats.update(stats["modes"][primary])
        stats.update(timing(active_rows, by_seq, area.scale, software))
        stats.update(end=last["end"], up=last["up"], final_native_pt=last["final_native_pt"],
                     final_presented_pt=last["final_presented_pt"])
        for key in ("input_samples", "input_batches", "contacts", "duration_ms", "path_distance_pt",
                    "pan_distance_pt", "native_pan_distance_pt", "host_pan_distance_pt"):
            vals = [r["metrics"][key] for r in results]
            stats[key] = sum(vals) if None not in vals else None
        stats["max_contacts"] = max(r["metrics"]["max_contacts"] for r in results)
        stats["cancelled"] = any(r["metrics"]["cancelled"] for r in results)
        # Legacy whole-run release metrics refer to the final lift.
        for key in last:
            if "release" in key or "inertia" in key or "projected_target" in key:
                stats[key] = last[key]
        for name in ("native", "presented"):
            excursions = [r["metrics"]["bounce_"+name] for r in results]
            stats["bounce_"+name] = max(excursions, key=lambda b: b["peak_pt"] or 0)
        a, b = stats["bounce_native"], stats["bounce_presented"]
        stats["peak_delta_pt"] = difference(a["peak_pt"], b["peak_pt"])
        stats["return_delta_ms"] = None  # Peak excursions may belong to different strokes.
    stats["gesture_count"] = len(results)
    stats["session"] = number(session, "sequence")
    stats["refresh_hz"] = number(area, "refreshHz") or None
    stats["deceleration_rate"] = number(area, "rate") or None
    stats["submission_comparison"] = comparison(all_cpu, "UIKit sample vs last submission, no shift")
    stats["submission_comparison"]["input_to_submit_ms"] = stats["input_to_submit_ms"]
    stats.update(diagnostics(events))  # Includes initial validation before ready.
    stats["gesture_latency_ms"] = {
        key: summary(r["metrics"][key] for r in results)
        for key in ("input_to_native_ms", "input_to_submit_ms", "input_to_presented_ms", "onset_delta_ms")
    }
    return dict(metrics=stats, frames=frames, gestures=results)


def metrics(events):
    """Legacy validated tuple. analyze_run also exposes partial evidence to the report."""
    run = analyze_run(events)
    stats = run["metrics"]
    primary = stats["primary_mode"]
    pairs = [p for g in run["gestures"] for p in g["modes"][primary]]
    if primary == "commit" and not stats["software"]:
        start = stats["start"]
        frames = run["frames"]
        for key, label in (("submit", "submission"), ("presented", "Metal")):
            series = sorted((f[key], f["seq"], f.get("y")) for f in frames if key in f)
            baseline = previous(series, start)
            if not baseline or baseline[2] is None:
                raise ValueError(f"missing {label} baseline before input")
        if not any(t >= start and y is not None for t, _, y in series):
            raise ValueError("no decoded drawable after input")
        if not any(e.event == "commit" and 0 < e.model <= start and number(e, "y") is not None for e in events):
            raise ValueError("missing UIKit baseline before input")
        if not pairs or pairs[-1]["t"] < stats["up"]:
            raise ValueError("missing native updates after contact")
    if not pairs or pairs[-1]["delta"] is None:
        raise ValueError("missing decoded position at end of run")
    if not stats["compared_frames"]:
        raise ValueError("neither side moved")
    return stats, pairs, run["frames"]


def check_pixels(run, mode, budget):
    """Test each gesture separately. Idle or incomplete strokes cannot pass."""
    if not run["gestures"]:
        return False
    for g in run["gestures"]:
        stats = g["metrics"]
        name = mode or stats["primary_mode"]
        score = stats["modes"][name]
        if (not score["complete"] or not score["compared_frames"] or stats["missing_markers"]
                or (name in ("commit", "presentation") and stats["missing_presentations"])):
            return False
        if score["max_abs_px"] > budget or abs(score["final_error_px"]) > budget:
            return False
    return True


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inputs", nargs="+")
    parser.add_argument("--scroll-view", action="store_true", help="compare the UIKit reference (default)")
    parser.add_argument("--mode", choices=MODES, help="score this clock (default frame, legacy commit)")
    parser.add_argument("--require-exact", action="store_true", help="require valid motion and identical device pixels")
    parser.add_argument("--max-error-px", type=float, help="fail above a device-pixel error budget")
    parser.add_argument("--summary", type=Path, help="write aggregate metrics for each input as JSON")
    args = parser.parse_args()
    files = list(paths(args.inputs))
    if not files:
        parser.error("no scroll.csv files")
    if args.max_error_px is not None and not (0 <= args.max_error_px < math.inf):
        parser.error("--max-error-px must be finite and nonnegative")
    if args.summary and any(args.summary.resolve() == p.resolve() for p in files):
        parser.error("summary would overwrite a recording")
    budget = 0 if args.require_exact else args.max_error_px
    failed = False
    summary_rows = []
    for path in files:
        events = []
        try:
            events = read(path)
            data = analyze_run(events)
            stats = data["metrics"]
            mode = args.mode or stats["primary_mode"]
            data["samples"] = [p for g in data["gestures"] for p in g["modes"][mode]]
            data["mode"] = mode
            score = stats["modes"][mode]
            filename = "analysis.json" if len(files) == 1 or path.name == "scroll.csv" else path.stem+".analysis.json"
            with path.with_name(filename).open("w") as stream:
                json.dump(data, stream, indent=2, allow_nan=False)
            ok = check_pixels(data, mode, budget) if budget is not None else bool(
                score["compared_frames"] and not score["unknown_samples"] and not stats["missing_markers"])
            row = dict(path=str(path), mode=mode, passed=ok, pixel_match_pct=score["pixel_match_pct"],
                       max_abs_px=score["max_abs_px"], metrics=stats)
            failed |= not ok
        except (ValueError, OSError) as exc:
            # A failed initial layout validation can prevent all touches.
            # Retain its evidence in the cross-run summary.
            source = next((number(e, "source") for e in events
                           if e.event in ("session", "ready", "bounds")), None)
            row = dict(path=str(path), error=str(exc), passed=False,
                       metrics=dict(workload=SOURCES.get(source), **diagnostics(events)))
            failed = True
        summary_rows.append(row)
        print(json.dumps(row, allow_nan=False))
    if args.summary:
        args.summary.write_text(json.dumps(summary_rows, indent=2, allow_nan=False))
    raise SystemExit(int(failed))


if __name__ == "__main__":
    main()
