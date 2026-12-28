"""Inspect browser_tracing snapshots from scroll.py --trace FILE.

The example has one content document (target 1) and separate controls.
Join the producer's BeginFrame to its exact Viz submission, even if Display
drew it on a later tick. An ACK confirms buffer consumption, not scanout.
"""
import json
import sys
from collections import Counter, defaultdict
from pathlib import Path
from statistics import median

# cc/scheduler/scheduler.h FrameSkippedReason
REASONS = ("recover_latency", "no_damage", "waiting_on_main", "draw_throttled")


def frame(event):
    fields = event["fields"]
    return fields["source_id"], fields["id"]


def surface(event):
    fields = event["fields"]
    return fields["surface_id_hi"], fields["surface_id_lo"], fields["submission"]


def summarize(snapshot):
    if snapshot["dropped_events"] or snapshot["active"]:
        raise ValueError("Analysis needs a complete, stopped recording")
    events = defaultdict(list)
    for event in snapshot["instants"] + snapshot["spans"]:
        events[event["name"]].append(event)

    def content(name):
        return [e for e in events[name] if e["context"]["target_id"] == 1]

    def key(event):
        fields = event["fields"]
        return fields["tab_id"], fields["document_generation"], fields["frame_token"]

    # Multiple inputs can feed the same queued update. Immediate dispatch
    # and phase-boundary flushes do not have a delivery BeginFrame.
    delivered = {e["fields"]["batch"]: frame(e) for e in content("ScrollDelivery")
                 if e["fields"]["batch"]}
    moved = {(frame(e), e["fields"]["index"]) for e in content("ScrollResult")
             if e["fields"]["did_scroll"]}
    samples = Counter(e["context"]["input_id"] for e in events["WheelSample"])
    # Older Web probes timestamped WheelSample at worker receipt. New ones
    # preserve the original DOM time and mark worker receipt independently.
    arrivals = events["WheelReceived"] or events["WheelSample"]
    observed = {e["context"]["input_id"]: e["start_ns"] for e in arrivals}
    routed = {e["context"]["input_id"]: e["start_ns"] for e in content("CompositorWheel")}
    inputs = {}
    for e in content("ScrollQueued"):
        fields = e["fields"]
        input_id = e["context"]["input_id"]
        producer = delivered.get(fields["batch"])
        if input_id and samples[input_id] == 1 and (producer, fields["index"]) in moved:
            inputs[input_id] = producer

    prepared = {key(e): frame(e) for e in events["Window.Prepared"] if e["fields"]["tab_id"]}
    submitted = {surface(e): (key(e), prepared[key(e)]) for e in events["Window.SurfaceSubmitted"]
                 if key(e) in prepared}
    acked = {e["fields"]["present_sequence"] for e in events["Window.SwapAck"]}
    used = set()
    for e in events["Window.Aggregated"]:
        if surface(e) not in submitted:
            continue  # Previously active surface or controls.
        token, producer = submitted[surface(e)]
        assert producer == frame(e) and token[2] == e["fields"]["frame_token"]
        if e["fields"]["present_sequence"] in acked:
            used.add(producer)
    # An early no-damage ACK can precede a real submission for that ID.
    # Classify only producer opportunities during the wheel stream.
    reasons = {frame(e): REASONS[int(e["fields"]["reason"])]
               for e in content("Compositor.Scheduler.DidNotProduceFrame")}
    produced = set(prepared.values())
    pulse = {(e["context"]["source_id"], e["context"]["frame_id"]):
             e["start_ns"] + e["fields"]["delivery_lateness_ms"] * 1e6
             for e in events["VSync"]}
    skips = Counter()
    late = []
    start, end = min(observed.values(), default=0), max(observed.values(), default=0)
    for e in content("ScrollDelivery"):
        current = frame(e)
        at = e["start_ns"]
        if current in produced or not start < at < end:
            continue
        skips[reasons.get(current, "unknown")] += 1
        if e["fields"]["updates"] or current not in pulse:
            continue
        # Count a cycle only if a unique wheel sample preceded the physical
        # callback, reached cc after sampling, and moved a later frame.
        delays = [routed[i] - at for i, later in inputs.items()
                  if i in routed and i in observed and observed[i] < pulse[current] <= at < routed[i]
                  and current[0] == later[0] and current[1] < later[1]]
        if delays:
            late.append(min(delays))
    return {
        "wheel_samples": sum(samples.values()),
        "queued_inputs": len(content("ScrollQueued")),
        "deliveries": len(content("ScrollDelivery")),
        "empty_deliveries": sum(not e["fields"]["updates"] for e in content("ScrollDelivery")),
        "without_submission_during_wheel": dict(skips),
        "wheel_overtaken_by_tick": len(late),
        "median_late_by_ms": round(median(late) / 1e6, 3) if late else None,
        "queued_scroll_frames": len({f for f, _ in moved}),
        "prepared": len(prepared),
        "aggregated_and_acked": len(used),
        "wheel_samples_linked_to_scroll": len(inputs),
        "wheel_samples_linked_to_ack": sum(f in used for f in inputs.values()),
    }


if __name__ == "__main__":
    for path in sys.argv[1:]:
        print(path, json.dumps(summarize(json.loads(Path(path).read_text())), indent=2))
