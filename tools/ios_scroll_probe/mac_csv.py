"""Decode the headerless software Probe log in writer order, before time sorting."""
from collections import deque
import math
from types import SimpleNamespace


# Column order from the original Probe.m fprintf calls. Times are seconds
# since scene creation. input coordinates are local to RCSurface.
FIELDS = {
    "ready": "width height y scale rate",
    "bounds": "target",
    "present": "y sequence",
    "input": "delivery rawPhase x y batchCount native rc rawActive contact",
    "frame": "display targetTime y rc sequence vx vy dragging decelerating",
    "commit": "model deadline y rc sequence",
    "scroll": "y panY phase",
    "pan": "phase x y touchType",
    "nativePan": "phase x y",
    "hostPan": "phase hasPan recognized x y releaseStep vx vy",
    "panVelocity": "vx vy",
    "rebase": "x y",
    "drag": "y",
    "release": "y vx vy target",
    "settled": "y",
}
INTEGER = set("sequence rawPhase batchCount rawActive contact dragging decelerating phase "
              "touchType hasPan recognized".split())
TOUCH_PHASE = {0: 0, 1: 1, 3: 2, 4: 3}  # UITouchPhase, excluding Stationary


def read(rows):
    ready = submission = host = current = None
    gesture = active = 0
    coalesced = []
    pending = deque()
    for line, row in enumerate(rows, 1):
        if not row:
            continue
        tag = row[0]
        kind = "input" if tag == "contact" else tag
        if kind not in FIELDS or len(row) != len(FIELDS[kind].split()) + 2:
            raise ValueError(f"invalid Mac probe CSV at row {line} ({tag})")
        values = {k: int(v) if k in INTEGER else float(v)
                  for k, v in zip(FIELDS[kind].split(), row[2:])}
        e = SimpleNamespace(event=kind, t=float(row[1]), software=True, **values)
        if not math.isfinite(e.t):
            raise ValueError(f"invalid event timestamp at row {line}")
        if kind == "ready":
            ready = e
            e.x, e.source = 0, 0
        elif kind == "bounds":
            if ready is None:
                raise ValueError("Mac bounds before ready")
            ready.target = e.target
            ready.contentHeight = ready.height + e.target
            e = SimpleNamespace(**dict(vars(ready), event=kind, t=e.t))
        elif kind == "present":
            # The serial advanced only for a decoded, accepted bitmap.
            e.event = "softwareSubmit"
            submission = e
        elif kind in ("frame", "commit"):
            e.valid = int(submission is not None and e.sequence == submission.sequence
                          and e.rc == submission.y and math.isfinite(e.rc))
            if kind == "frame":
                e.flags = e.dragging | e.decelerating << 1
                e.period = e.targetTime - e.display
        elif kind == "input":
            # Secondary downs and intermediate lifts were written *instead*
            # of input rows. Only UITouch uses the old phase numbering.
            if e.rawPhase not in TOUCH_PHASE:
                raise ValueError(f"unexpected UITouchPhase {e.rawPhase} at row {line}")
            e.rawEvent, e.phase = tag, TOUCH_PHASE[e.rawPhase]
            if not active and e.phase == 0:
                gesture += 1
            e.gesture = gesture
            e.active = active = e.rawActive - int(e.phase >= 2)
            e.sampleTime = e.t
            if submission and e.rc == submission.y:
                e.sequence = submission.sequence
            if (e.batchCount < 1 or coalesced and
                    (coalesced[0].contact, coalesced[0].batchCount) != (e.contact, e.batchCount)):
                raise ValueError(f"invalid coalesced samples at row {line}")
            coalesced.append(e)
            e.flags = int(len(coalesced) == e.batchCount)
            if e.flags:
                pending.append(coalesced)
                coalesced = []
        elif kind in ("pan", "nativePan", "hostPan", "panVelocity", "release"):
            e.gesture = gesture
            # All changed touches precede [super sendEvent:]. The writer
            # then emits nativePan, pan and any bridge sample per touch.
            if kind == "pan" and pending:
                group = pending.popleft()
                current = group[-1]
                for point in group:
                    point.touchType = e.touchType
                e.sampleTime, e.contact = current.t, current.contact
            elif kind == "hostPan":
                host = e
                e.rebased = 0
                e.released = int(e.hasPan and e.phase == 2)
                if current and current.gesture == gesture and current.phase == e.phase:
                    e.sampleTime, e.contact = current.t, current.contact
            elif kind == "nativePan" and pending:
                e.sampleTime = pending[0][-1].t
        elif kind == "rebase" and host is not None:
            host.rebased = 1
        yield e
    if coalesced:
        raise ValueError("incomplete Mac coalesced samples")
