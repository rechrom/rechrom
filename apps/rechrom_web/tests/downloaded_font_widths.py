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


# FontFaceSet.load returns the selected segmented face even when several
# declarations share the same resource. Use object identity, so this tests
# width selection independently of whether the font has a wdth axis.
STRETCH = """<!doctype html><script>
const faces = ["100%", "75%", "125%"].map(stretch =>
    new FontFace("Widths", "url(/regular.ttf)", {stretch}));
faces.forEach(face => document.fonts.add(face));
const widths = ["normal", "condensed", "expanded", "ultra-expanded",
                "ultra-condensed", "semi-condensed", "semi-expanded"];
Promise.all(widths.map(async width => {
  const matches = await document.fonts.load(width + " 36px Widths");
  return matches.map(face => faces.indexOf(face));
})).then(ids => fetch("/dimensions?" + encodeURIComponent(JSON.stringify(ids))));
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


# Text measurements alone cannot detect replay with the wrong glyph IDs.
# Compare the same downloaded font at the same origin, first alone and
# then in a child whose parent has its own system-font catalog.
GLYPHS = """<!doctype html><style>
body { margin:0; font:32px/48px Isolated }
</style>""" + FACE + """<body><script>
document.fonts.load("32px Isolated").then(() => {
  document.body.textContent = "A quick test 0123";
  document.body.style.backgroundColor = "#e6ffdc";
  fetch("/ink");
});
</script>"""
EMBEDDED = """<!doctype html><style>
body { margin:0; font:32px/48px Arial }
iframe { display:block; border:0; width:480px; height:64px }
</style><iframe src="/frame.html"></iframe>Parent document"""


def painted_text(browser, host, embedded):
    page = browser.new_page(viewport={"width": 920, "height": 800}, device_scale_factor=1)
    main = EMBEDDED if embedded else GLYPHS
    page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=main))
    page.route("**/frame.html", lambda r: r.fulfill(content_type="text/html", body=GLYPHS))
    page.route("**/regular.ttf", lambda r: r.fulfill(content_type="font/ttf", path=FONT))
    page.route("**/ink", lambda r: r.fulfill(status=204))
    try:
        with page.expect_request("**/ink", timeout=60000):
            page.goto(host, wait_until="commit")
        # Locate the colored strip below the browser UI. Wait for both
        # foreground and background before comparing the pixel buffer.
        return page.wait_for_function("""() => {
          const ctx = document.querySelector("canvas").getContext("2d");
          const col = ctx.getImageData(460, 0, 1, 200).data;
          for (let y = 0; y < 200; y++) {
            if (col[4*y] !== 230 || col[4*y+1] !== 255 || col[4*y+2] !== 220) continue;
            const row = ctx.getImageData(0, y, 400, 48).data;
            const ink = [];
            for (let i = 0; i < row.length; i += 4) {
              if (row[i] < 230) ink.push([i, row[i]]);
            }
            if (ink.length > 100) return ink;
          }
          return false;
        }""", timeout=15000).json_value()
    finally:
        page.close()


# Canvas may resolve all generic families to the same system fallback.
# Check coverage against a known face with no CJK glyphs in its cmap.
def check_platform_coverage(browser, host):
    page = browser.new_page()
    worker = """
      import {fontImports} from './rechrom/fonts.js';
      const face = new FontFace("Latin", "url(/regular.ttf)");
      self.fonts.add(await face.load());
      const memory = new WebAssembly.Memory({initial: 1});
      new Uint8Array(memory.buffer).set(new TextEncoder().encode(face.family));
      const api = fontImports(memory, true);
      postMessage([0, 65, 0x7532, 0x3002].map(c => api.matches(0, face.family.length, c)));
    """
    page.route("**/coverage.js", lambda r: r.fulfill(content_type="text/javascript", body=worker))
    page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body="<!doctype html>"))
    page.route("**/regular.ttf", lambda r: r.fulfill(content_type="font/ttf", path=FONT))
    try:
        page.goto(host + "welcome.html")
        coverage = page.evaluate("""() => new Promise((resolve, reject) => {
          const worker = new Worker("coverage.js", {type: "module"});
          worker.onmessage = e => resolve(e.data);
          worker.onerror = e => reject(e.message);
          setTimeout(() => reject("font coverage timeout"), 10000);
        })""")
        assert coverage == [True, True, False, False], coverage
    finally:
        page.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        host = sys.argv[1].rstrip("/") + "/"
        check_platform_coverage(browser, host)
        expected = sample(browser, host, True)
        actual = sample(browser, host, False)
        assert actual == expected, (actual, expected)
        expected = sample(browser, host, True, STRETCH)
        assert all(len(group) == 1 for group in expected), expected
        actual = sample(browser, host, False, STRETCH)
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
        standalone = painted_text(browser, host, False)
        framed = painted_text(browser, host, True)
        assert framed == standalone, (len(framed), len(standalone))
        print("Downloaded font metrics and local-frame glyph replay verified", browser.version)
        browser.close()
