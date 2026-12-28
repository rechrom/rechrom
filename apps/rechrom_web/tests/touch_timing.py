"""Check one TouchAdmission per DOM pointer event with --scroll-probe."""
import argparse
import json
import os

from playwright.sync_api import sync_playwright


def check(page):
    page.wait_for_function("document.querySelector('output')?.hidden")
    ui = page.workers[0]
    assert ui.evaluate("self.startScrollTrace?.()"), "Build with --scroll-probe"
    # Use real touch contacts for capture, then supply deterministic histories.
    # A native move may or may not be coalesced on a given display.
    page.evaluate("""() => {
        window.contacts = [];
        document.querySelector('canvas').addEventListener('pointerdown',
            e => contacts.push(e.pointerId));
    }""")
    cdp = page.context.new_cdp_session(page)
    cdp.send("Emulation.setTouchEmulationEnabled", dict(enabled=True, maxTouchPoints=5))
    cdp.send("Input.dispatchTouchEvent", dict(type="touchStart", touchPoints=[
        dict(x=300, y=420, id=1), dict(x=440, y=420, id=2)]))
    page.wait_for_function("contacts.length === 2")
    page.wait_for_timeout(40)
    page.evaluate("""() => {
        const canvas = document.querySelector('canvas');
        const [first, second] = contacts, now = performance.now();
        const point = (id, y, age) => {
            const e = new PointerEvent('pointermove', {pointerId: id, pointerType: 'touch',
                clientX: 440, clientY: y, pressure: .5, width: 12, height: 10, buttons: 1});
            Object.defineProperty(e, 'timeStamp', {value: now - age});
            return e;
        };
        const move = (y, age, getCoalescedEvents) => {
            const e = point(second, y, age);
            Object.defineProperty(e, 'getCoalescedEvents', {value: getCoalescedEvents});
            canvas.dispatchEvent(e);
        };
        // Two earlier samples, a foreign contact, a duplicate and the parent.
        move(390, 12, () => [point(second, 410, 20), point(first, 420, 18),
            point(second, 400, 16), point(second, 400, 16), point(second, 390, 12)]);
        move(380, 8, () => []);
        move(370, 4, undefined);
    }""")
    cdp.send("Input.dispatchTouchEvent", dict(type="touchEnd", touchPoints=[]))
    page.wait_for_timeout(300)
    trace = json.loads(ui.evaluate("stopScrollTrace()"))
    assert not trace["dropped_events"]
    packets = sorted((e for e in trace["spans"] if e["name"] == "TouchAdmission"),
                     key=lambda e: e["start_ns"])
    counts = [e["fields"]["samples"] for e in packets]
    assert counts == [1, 1, 3, 1, 1, 1, 1], counts
    for i in (2, 3):
        delta = (packets[i+1]["start_ns"] - packets[i]["start_ns"]) / 1e6
        assert abs(delta - 4) < .1, delta
    print("Two contacts, one batched move, two single moves and two releases:", counts)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url")
    parser.add_argument("--chromium", default=os.environ.get("CHROMIUM"))
    args = parser.parse_args()
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=args.chromium)
        try:
            page = browser.new_page(viewport={"width": 960, "height": 640}, has_touch=True)
            page.goto(args.url, wait_until="commit")
            check(page)
        finally:
            browser.close()
