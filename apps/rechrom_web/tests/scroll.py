"""Measure scrolling in a loaded Web SDK example using its real host clock.

Start examples/browser-in-browser/server.mjs with --url pointing at a long
document and pass its local URL here. The guest must be ready before replay.
For frame diagnostics build the example with --scroll-probe and pass
--trace scroll.json here. Inspect the same snapshot with scroll_trace.py.
Use a regular build without tracing for throughput measurements.
"""
import argparse
import json
import os
from pathlib import Path

from playwright.sync_api import sync_playwright

from output import PROBE


def trackpad_events():
    fixture = Path(__file__).resolve().parents[2] / "rechrom_desktop/fixtures/trackpad_scroll.jsonl"
    events = []
    for line in fixture.read_text().splitlines():
        item = json.loads(line)
        # The Mac recording uses Cocoa scroll direction and physical deltas.
        # DOM deltaMode=0 is in CSS pixels, positive towards the document end.
        scale = item["consumer_scale"]
        events.append([item["delivery_offset_ns"] / 1e6, item["cursor_x"], item["cursor_y"],
                       -item["host_delta_x"] / scale, -item["host_delta_y"] / scale,
                       item["momentum_phase"] != 0])
    return events


REPLAY = """async ({events, duration}) => {
  const canvas = document.querySelector('canvas');
  const wheel = (x, y, dx, dy, momentum = false) => canvas.dispatchEvent(new WheelEvent('wheel', {
    bubbles: true, cancelable: true, clientX: x, clientY: y, deltaX: dx, deltaY: dy, momentum
  }));
  const start = performance.now();
  let pulses = 0, sent = 0, distance = 0, done = false;
  function tick(t) {
    if (done) return;
    pulses++;
    if (!events) {
      // Same velocity on 60 Hz and 120 Hz hosts, including delayed frames.
      const next = Math.round(Math.max(0, t - start) * 0.28);
      if (next > distance) {
        wheel(630, 450, 0, next - distance);
        distance = next;
        sent++;
      }
    }
    requestAnimationFrame(tick);
  }
  requestAnimationFrame(tick);
  if (events) {
    for (const [ms, x, y, dx, dy, momentum] of events) {
      const wait = start + ms - performance.now();
      if (wait > 0) await new Promise(resolve => setTimeout(resolve, wait));
      if (dx || dy) {
        wheel(x, y, dx, dy, momentum);
        sent++;
      }
    }
  } else {
    await new Promise(resolve => setTimeout(resolve, duration));
  }
  done = true;
  const end = performance.now();
  const times = largeFrames.filter(t => t >= start && t < end);
  const gaps = times.slice(1).map((t, i) => t - times[i]).sort((a, b) => a - b);
  return { inputs: sent, hostHz: pulses * 1000 / (end - start),
           canvasFps: times.length * 1000 / (end - start),
           p95ms: gaps[Math.floor(gaps.length * .95)], frames: times.length };
}"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url")
    parser.add_argument("--chromium", default=os.environ.get("CHROMIUM"))
    parser.add_argument("--dpr", type=int, choices=(1, 2), default=2)
    parser.add_argument("--trackpad", action="store_true", help="replay the recorded Mac gesture")
    parser.add_argument("--settle", type=float, default=20, help="guest load time in seconds")
    parser.add_argument("--trace", type=Path, help="save the engine snapshot from a --scroll-probe build")
    parser.add_argument("--trace-category", action="append", default=[],
                        help="include an additional browser_tracing category, e.g. compositor.draw (repeatable)")
    args = parser.parse_args()
    if args.trace_category and not args.trace:
        parser.error("--trace-category requires --trace")
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=args.chromium)
        try:
            page = browser.new_page(viewport={"width": 960, "height": 640}, device_scale_factor=args.dpr)
            errors = []
            page.on("pageerror", lambda e: errors.append(str(e)))
            page.add_init_script(PROBE)
            page.goto(args.url, wait_until="commit")
            page.wait_for_function("document.querySelector('output')?.hidden")
            page.wait_for_timeout(args.settle * 1000)
            assert page.locator("output").is_hidden(), page.locator("output").inner_text()
            before = page.locator("canvas").screenshot()
            if args.trace:
                # The SDK starts the UI worker first. Other workers enter
                # synchronous WASI thread functions and cannot service JS.
                ui = page.workers[0]
                if not ui.evaluate("extra => self.startScrollTrace?.(extra)", args.trace_category):
                    raise RuntimeError("Build the Web example with --scroll-probe to enable tracing")
            result = page.evaluate(REPLAY, {
                "events": trackpad_events() if args.trackpad else None, "duration": 4200,
            })
            page.wait_for_timeout(300)
            if args.trace:
                raw = ui.evaluate("self.stopScrollTrace()")
                args.trace.write_text(raw, encoding="utf-8")
                snapshot = json.loads(raw)
                if snapshot["dropped_events"]:
                    raise RuntimeError(f"Truncated trace in {args.trace}, shorten the recording")
                from scroll_trace import summarize
                summary = summarize(snapshot)
                print(json.dumps(summary))
                if not summary["wheel_samples"] or not summary["aggregated_and_acked"]:
                    raise RuntimeError("Missing input or acknowledged content in scroll trace")
            assert not errors, errors
            assert page.locator("output").is_hidden(), page.locator("output").inner_text()
            assert result["frames"] > 1 and page.locator("canvas").screenshot() != before, (
                "No sustained scroll updates. Check the guest page and load time."
            )
            print(page.title(), args.dpr, json.dumps(result))
        finally:
            browser.close()


if __name__ == "__main__":
    main()
