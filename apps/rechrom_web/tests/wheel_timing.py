"""Run against the static Web example built with --scroll-probe."""
import argparse
import json
import os

from playwright.sync_api import sync_playwright


def check(page):
    page.wait_for_function("document.querySelector('output')?.hidden")
    ui = page.workers[0]
    assert ui.evaluate("self.startScrollTrace?.()"), "Build with --scroll-probe"
    # Create the events a few frames apart but dispatch both in the same turn.
    # Stamping them at dispatch or on the worker loses the original interval.
    interval = page.evaluate("""async () => {
        const canvas = document.querySelector('canvas');
        const wheel = () => new WheelEvent('wheel', {
            bubbles: true, cancelable: true, clientX: 600, clientY: 400, deltaY: 16
        });
        const first = wheel();
        await new Promise(resolve => setTimeout(resolve, 80));
        const second = wheel();
        canvas.dispatchEvent(first);
        canvas.dispatchEvent(second);
        return second.timeStamp - first.timeStamp;
    }""")
    # Let the gesture end and the example's scrollbars settle. The host
    # clock must keep ticking after the engine stops requesting frames.
    page.wait_for_timeout(1500)
    trace = json.loads(ui.evaluate("stopScrollTrace()"))
    assert not trace["dropped_events"]
    idle = [e for e in trace["instants"] if e["name"] == "VSync" and not e["fields"]["requested"]]
    assert len(idle) >= 2, "The Web display clock stopped between frame requests"
    samples = sorted((e for e in trace["instants"] if e["name"] == "WheelSample"),
                     key=lambda e: e["start_ns"])
    arrivals = {e["context"]["input_id"]: e["start_ns"] for e in trace["instants"]
                if e["name"] == "WheelReceived"}
    assert len(samples) == len(arrivals) == 2
    measured = (samples[1]["start_ns"] - samples[0]["start_ns"]) / 1e6
    assert interval > 50 and abs(measured - interval) < 1, (interval, measured)
    first = samples[0]
    delay = (arrivals[first["context"]["input_id"]] - first["start_ns"]) / 1e6
    assert delay >= interval - 1, (interval, delay)
    print(f"DOM interval {interval:.3f} ms, engine interval {measured:.3f} ms, "
          f"first sample to worker {delay:.3f} ms")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url")
    parser.add_argument("--chromium", default=os.environ.get("CHROMIUM"))
    args = parser.parse_args()
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=args.chromium)
        try:
            page = browser.new_page(viewport={"width": 960, "height": 640})
            page.goto(args.url, wait_until="commit")
            check(page)
        finally:
            browser.close()
