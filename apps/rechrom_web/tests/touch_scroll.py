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
const events = [];
for (const type of ['pointerdown', 'pointermove', 'pointercancel', 'pointerup',
                    'lostpointercapture', 'touchmove', 'touchend']) {
  window.addEventListener(type, e => {
    if (BLOCK && type === 'touchmove') e.preventDefault();
    events.push(type);
    if (type === 'touchend') setTimeout(() => {
      fetch('/samples?' + encodeURIComponent(JSON.stringify([scrollY, events])));
    }, 200);
  }, {passive: !BLOCK});
}
requestAnimationFrame(() => fetch('/ready'));
</script>"""


def drag(browser, policy, host=None):
    top = 86 if host else 0
    page = browser.new_page(
        viewport={"width": 390, "height": 700 + top}, device_scale_factor=2, has_touch=True
    )
    try:
        html = PAGE.replace("ACTION", "none" if policy == "none" else "auto")
        html = html.replace("BLOCK", "true" if policy == "prevent" else "false")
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

        page.wait_for_timeout(250)
        touch("Start", 580)
        for n in range(1, 13):
            touch("Move", 580 - n * 35)
            page.wait_for_timeout(50)
        page.wait_for_timeout(180)
        with page.expect_request("**/samples?*") as result:
            touch("End")
        y, events = json.loads(unquote(result.value.url.split("?", 1)[1]))
        # Move samples may coalesce. Cancellation must be unique, with no
        # subsequent pointermove, even though touch events keep flowing.
        assert "pointermove" in events and "touchmove" in events, events
        if "pointercancel" in events:
            tail = events[events.index("pointercancel") + 1:]
            assert "pointermove" not in tail and "touchmove" in tail, events
        return y > 0, [e for e in events if e not in ("pointermove", "touchmove")]
    finally:
        page.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        for policy in ("auto", "none", "prevent"):
            expected = drag(browser, policy)
            assert expected[0] == (policy == "auto"), expected
            actual = drag(browser, policy, sys.argv[1])
            assert actual == expected, (policy, actual, expected)
            print(policy, actual)
        browser.close()
