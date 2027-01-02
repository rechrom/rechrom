"""Only a change of window activation should revise the toolbar (--scroll-probe)."""

import json
import os
import sys

from playwright.sync_api import sync_playwright


def check(page, url):
    page.route("**/welcome.html", lambda r: r.fulfill(
        content_type="text/html", body="<!doctype html><title>Focus</title>Ready"
    ))
    with page.expect_request("**/welcome.html", timeout=60000):
        page.goto(url, wait_until="commit")
    page.wait_for_function("document.querySelector('output')?.hidden")
    ui = page.workers[0]
    canvas = page.locator("canvas")

    def revisions(action):
        assert ui.evaluate("self.startScrollTrace?.(['browser'])"), "Build with --scroll-probe"
        canvas.evaluate("canvas => canvas." + action)
        page.wait_for_timeout(700)
        trace = json.loads(ui.evaluate("self.stopScrollTrace()"))
        assert not trace["dropped_events"]
        return {e["fields"]["embedder_revision"] for e in trace["instants"]
                if e["name"] == "DisplayPageFrameReceived" and e["fields"]["tab_id"] == 0}

    # Let the initial title and page loading indicator settle. The window
    # starts active, even though the host canvas has not yet taken focus.
    page.wait_for_timeout(1000)
    changes = [revisions(action) for action in (
        "focus()", "blur()", "focus()", "dispatchEvent(new FocusEvent('focus'))"
    )]
    assert list(map(bool, changes)) == [False, True, True, False], changes
    assert max(changes[1]) < min(changes[2]), changes
    print("Toolbar revisions during activation", changes)


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        try:
            check(browser.new_page(viewport={"width": 390, "height": 786},
                                   device_scale_factor=2, has_touch=True), sys.argv[1])
        finally:
            browser.close()
