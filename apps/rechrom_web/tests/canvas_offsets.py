"""Check canvas hit testing and mouse drag deltas in a guest document."""

import json
import os
import sys
from urllib.parse import unquote, urlsplit

from playwright.sync_api import sync_playwright


PAGE = """<!doctype html><style>
body {margin:0}
canvas {position:absolute; left:50px; top:40px; border:4px solid #048; background:#19c87b}
</style><canvas width="500" height="300"></canvas>
<script>
const canvas = document.querySelector('canvas');
const results = {};
for (const type of ['pointerdown', 'mousedown', 'click']) {
  canvas.addEventListener(type, event => {
    results[type] = [event.clientX, event.clientY, event.offsetX, event.offsetY];
    if (type === 'click') fetch('/offsets?' + encodeURIComponent(JSON.stringify(results)));
  });
}
// Capture the same drag through both pointer and compatibility mouse events.
const drag = {};
for (const type of ['pointerdown', 'mousedown', 'pointermove', 'mousemove', 'pointerup', 'mouseup']) {
  canvas.addEventListener(type, event => {
    if (type.endsWith('move') && !(event.buttons & 1)) return;
    drag[type] = [event.screenX, event.screenY, event.movementX, event.movementY, event.timeStamp];
    if (type === 'mouseup' && drag.mousemove)
      fetch('/drag?' + encodeURIComponent(JSON.stringify(drag)));
  });
}
</script>"""


def check(browser, url):
    page = browser.new_page(viewport={"width": 900, "height": 640})
    page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=PAGE))
    page.route("**/offsets?*", lambda r: r.fulfill(status=204))
    page.route("**/drag?*", lambda r: r.fulfill(status=204))
    try:
        page.goto(url, wait_until="commit")
        # The outer toolbar height can change independently of the document.
        page.wait_for_function("""() => {
          const ctx = document.querySelector('canvas').getContext('2d');
          return ctx.getImageData(220, 220, 1, 1).data[1] === 200;
        }""", timeout=60000)
        with page.expect_request("**/offsets?*") as request:
            page.mouse.click(220, 220)
        events = json.loads(unquote(urlsplit(request.value.url).query))
        for name in ("pointerdown", "mousedown", "click"):
            x, y, ox, oy = events[name]
            assert (ox, oy) == (x - 54, y - 44), (name, events)
        print("Canvas offsets", events)

        with page.expect_request("**/drag?*") as request:
            page.mouse.down()
            page.mouse.move(253, 207)
            page.mouse.up()
        drag = json.loads(unquote(urlsplit(request.value.url).query))
        for prefix in ("pointer", "mouse"):
            down, move, up = (drag[prefix + kind] for kind in ("down", "move", "up"))
            assert (move[0] - down[0], move[1] - down[1]) == (33, -13), drag
            assert move[2:4] == [33, -13], drag
            assert down[4] <= move[4] <= up[4], drag
        print("Pointer and mouse drag deltas", drag["mousemove"][2:4])
    finally:
        page.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        check(browser, sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8080/")
        browser.close()
