"""Compare UA takeover of a touch pointer with Chromium (--full-web-api)."""

import json
import os
import sys
from urllib.parse import unquote

from playwright.sync_api import sync_playwright


PAGE = """<!doctype html>
<meta name="viewport" content="width=device-width,initial-scale=1">
<style>body { margin:0; height:4000px; touch-action:ACTION }</style>
<body><script>
let events = [], cancelable = {}, startY = 0, step = 0;
function preventMove(e) { e.preventDefault(); }
for (const type of ['pointerdown', 'pointermove', 'pointercancel', 'pointerup',
                    'lostpointercapture', 'touchstart', 'touchmove', 'touchend']) {
  window.addEventListener(type, e => {
    if (SWITCH_AXIS && type === 'pointerdown') {
      // Force moves to arrive while this pointerdown is still on the stack.
      const until = performance.now() + 140;
      while (performance.now() < until) {}
    }
    if (BLOCK && type === 'touchmove') e.preventDefault();
    if (type === 'touchstart') startY = scrollY;
    if (!(type in cancelable)) cancelable[type] = e.cancelable;
    events.push(type);
    if (type === 'touchend') setTimeout(() => {
      const sample = [scrollY > startY, events, cancelable.touchstart, cancelable.touchmove];
      if (DYNAMIC && step === 0)
        window.addEventListener('touchmove', preventMove, {passive: false});
      if (DYNAMIC && step === 1)
        window.removeEventListener('touchmove', preventMove);
      if (DYNAMIC && step === 2) document.body.style.touchAction = 'none';
      if (DYNAMIC && step === 3) document.body.style.touchAction = 'auto';
      step++;
      events = [];
      cancelable = {};
      fetch('/samples?' + encodeURIComponent(JSON.stringify(sample)));
    }, 200);
  }, {passive: !BLOCK});
}
if (SWITCH_AXIS) {
  requestAnimationFrame(() => requestAnimationFrame(() => {
    document.body.style.touchAction = 'pan-x';
    requestAnimationFrame(() => fetch('/ready'));
  }));
} else {
  requestAnimationFrame(() => fetch('/ready'));
}
</script>"""


def drag(browser, policy, host=None):
    top = 86 if host else 0
    page = browser.new_page(
        viewport={"width": 390, "height": 700 + top}, device_scale_factor=2, has_touch=True
    )
    try:
        switch_axis = policy == "switch-axis"
        initial = {"prevent": "auto", "switch-axis": "pan-y"}.get(policy, policy)
        html = PAGE.replace("ACTION", initial)
        html = html.replace("SWITCH_AXIS", "true" if switch_axis else "false")
        html = html.replace("BLOCK", "true" if policy == "prevent" else "false")
        html = html.replace("DYNAMIC", "true" if policy == "auto" else "false")
        page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=html))
        page.route("**/ready", lambda r: r.fulfill(status=204))
        page.route("**/samples?*", lambda r: r.fulfill(status=204))
        with page.expect_request("**/ready", timeout=60000):
            page.goto(host or "https://touch.test/welcome.html", wait_until="commit")
        cdp = page.context.new_cdp_session(page)
        cdp.send("Emulation.setTouchEmulationEnabled", dict(enabled=True, maxTouchPoints=1))

        def touch(kind, y=None):
            points = [] if y is None else [dict(x=185, y=y + top, id=1)]
            cdp.send("Input.dispatchTouchEvent", dict(type="touch" + kind, touchPoints=points))

        # Keep one document and widget. A touch-action change must update
        # the hit region even when it has no effect on painted pixels.
        results = []
        for _ in range(5 if policy == "auto" else 1):
            page.wait_for_timeout(250)
            touch("Start", 580)
            for n in range(1, 13):
                touch("Move", 580 - n * 35)
                page.wait_for_timeout(7 if switch_axis else 50)
            page.wait_for_timeout(180)
            with page.expect_request("**/samples?*") as result:
                touch("End")
            sample = json.loads(unquote(result.value.url.split("?", 1)[1]))
            moved, events, start, move = sample
            # Move samples may coalesce. Cancellation must be unique, with no
            # subsequent pointermove, even though touch events keep flowing.
            assert "pointermove" in events and "touchmove" in events, events
            if "pointercancel" in events:
                tail = events[events.index("pointercancel") + 1:]
                assert "pointermove" not in tail and "touchmove" in tail, events
            sequence = [e for e in events if e not in ("pointermove", "touchmove")]
            results.append((moved, start, move, sequence))
        return results
    finally:
        page.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        for policy in ("auto", "none", "prevent", "pan-x", "pan-y", "manipulation", "switch-axis"):
            expected = drag(browser, policy)
            if policy == "auto":
                moves = [True, False, True, False, True]
            else:
                moves = [policy in ("pan-y", "manipulation")]
            assert [row[0] for row in expected] == moves, expected
            actual = drag(browser, policy, sys.argv[1])
            assert actual == expected, (policy, actual, expected)
            print(policy, actual)
        browser.close()
