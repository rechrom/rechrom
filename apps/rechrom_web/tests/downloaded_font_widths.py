"""Check downloaded glyph advances and wrapping against the host Chromium."""

import json
import os
from pathlib import Path
import sys
from urllib.parse import unquote, urlsplit

from playwright.sync_api import sync_playwright


FONT = Path(__file__).resolve().parents[3] / "assets/fonts/Roboto-Regular.ttf"
# At 36px the hinted and linear runs straddle 200px in Linux headless
# Chromium. Compare with the same browser so host hinting remains a choice
# of the platform. Digits isolate nominal strike advances and AVATAR also
# exercises the fractional positions that kerning adds after measurement.
PAGE = """<!doctype html><meta charset=utf-8><style>
@font-face { font-family: Custom; src: url(/regular.ttf) }
body { margin:0; font:36px/42px Custom,sans-serif; letter-spacing:-1px; font-kerning:none }
span { display:inline-block; white-space:nowrap }
.precise { text-rendering:geometricPrecision }
.kern { font-kerning:normal }
div { width:200px }
</style>
<span>12345 67890</span><span class=precise>12345 67890</span>
<span class=kern>AVATAR</span><span class="kern precise">AVATAR</span>
<div>12345 67890</div><div class=precise>12345 67890</div>
<script>
document.fonts.load("36px Custom").then(() => document.fonts.ready).then(() => {
  const dimensions = Array.from(document.querySelectorAll("span,div"),
      e => [e.getBoundingClientRect().width, e.offsetHeight]);
  fetch('/dimensions?' + encodeURIComponent(JSON.stringify(dimensions)));
});
</script>"""


# CSSFontSelector creates a FontFaceCache per Document. Only one side of
# this frame boundary declares Isolated. Measure fresh runs after the child
# loads so a cached layout from before the attachment cannot hide a leak.
FRAME = """<!doctype html><style>
span { display:inline-block; font:36px/42px Isolated,monospace; white-space:nowrap }
.reference { font-family:monospace }
</style><body><script>
function widths() {
  const pair = document.createElement("div");
  pair.innerHTML = '<span>iiiiii1111</span><span class="reference">iiiiii1111</span>';
  document.body.appendChild(pair);
  return Array.from(pair.children, el => el.getBoundingClientRect().width);
}
</script>"""
FACE = "<style>@font-face { font-family:Isolated; src:url(/regular.ttf) }</style>"
PARENT = """<script>
document.fonts.load("36px Isolated").then(() => {
  const before = widths();
  window.addEventListener("message", event => {
    const samples = [before, event.data, widths()];
    fetch("/dimensions?" + encodeURIComponent(JSON.stringify(samples)));
  }, {once:true});
  const frame = document.createElement("iframe");
  frame.src = "/frame.html";
  document.body.appendChild(frame);
});
</script>"""
CHILD = """<script>
document.fonts.load("36px Isolated").then(() => parent.postMessage(widths(), "*"));
</script>"""


def sample(browser, host, native, main=PAGE, child=None):
    page = browser.new_page(viewport={"width": 920, "height": 800})
    page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=main))
    if child is not None:
        page.route("**/frame.html", lambda r: r.fulfill(content_type="text/html", body=child))
    page.route("**/regular.ttf", lambda r: r.fulfill(content_type="font/ttf", path=FONT))
    page.route("**/dimensions?*", lambda r: r.fulfill(status=204))
    try:
        with page.expect_request("**/dimensions?*", timeout=60000) as report:
            page.goto(host + ("welcome.html" if native else ""), wait_until="commit")
        return json.loads(unquote(urlsplit(report.value.url).query))
    finally:
        page.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        host = sys.argv[1].rstrip("/") + "/"
        expected = sample(browser, host, True)
        actual = sample(browser, host, False)
        assert actual == expected, (actual, expected)
        for parent_owns_face in (False, True):
            main = FRAME + (FACE if parent_owns_face else "") + PARENT
            child = FRAME + ("" if parent_owns_face else FACE) + CHILD
            expected = sample(browser, host, True, main, child)
            before, inside, after = expected
            assert before == after and (before[0] != before[1]) == parent_owns_face, expected
            assert (inside[0] == inside[1]) == parent_owns_face, expected
            actual = sample(browser, host, False, main, child)
            assert actual == expected, (parent_owns_face, actual, expected)
        print("Downloaded font widths and line breaks match Chromium", browser.version)
        browser.close()
