"""Compare retained SVG changes in WebWasm with Chromium's screen geometry."""

import os
import sys

from playwright.sync_api import sync_playwright

PAGE = """<!doctype html><meta charset="utf-8">
<style>body { margin:0; background:white }</style>
<svg id="root" width="200" height="160">
  <rect width="6" height="6" fill="#22c6ac"/>
  <g id="moving"><g><rect id="box" x="8" y="10" width="14" height="9" fill="#ec184f"/></g></g>
  <g style="transform:translateX(50%)"><rect x="0" y="50" width="18" height="8" fill="#634bed"/></g>
  <g><rect x="15" y="65" width="20%" height="10" fill="#eeb519"/></g>
</svg>
<script>
const root = document.getElementById("root");
const moving = document.getElementById("moving");
const box = document.getElementById("box");
const changes = [
  () => moving.setAttribute("style", "transform:translate(40px,10px)"),
  () => moving.setAttribute("style", "transform:scale(2)"),
  () => root.setAttribute("width", "260"),
  () => box.setAttribute("width", "23"),
  () => root.setAttribute("viewBox", "0 0 130 80"),
  () => root.removeAttribute("viewBox"),
  () => moving.removeAttribute("style"),
];
document.addEventListener("click", () => changes.shift()());
</script>"""

# Measure the colored pixels actually presented by WebWasm. The first rectangle
# locates the guest viewport below the host's browser controls.
READ = """() => {
  const canvas = document.querySelector('canvas');
  const ctx = canvas?.getContext('2d');
  if (!ctx || !canvas.width || !canvas.height) return;
  const {data, width} = ctx.getImageData(0, 0, canvas.width, canvas.height);
  const boxes = new Map([0x22c6ac, 0xec184f, 0x634bed, 0xeeb519].map(
    key => [key, [canvas.width, canvas.height, -1, -1, 0]]));
  for (let i = 0; i < data.length; i += 4) {
    const b = boxes.get(data[i] << 16 | data[i+1] << 8 | data[i+2]);
    if (!b) continue;
    const x = i / 4 % width, y = Math.floor(i / 4 / width);
    b[0] = Math.min(b[0], x); b[1] = Math.min(b[1], y);
    b[2] = Math.max(b[2], x); b[3] = Math.max(b[3], y); b[4]++;
  }
  const [left, top] = boxes.get(0x22c6ac);
  return Array.from(boxes.values(), ([x,y,r,b,count]) =>
    [x-left, y-top, r-x+1, b-y+1, count]);
}"""


def check(browser, url, dpr):
    context = browser.new_context(viewport={"width": 460, "height": 360},
                                  device_scale_factor=dpr)
    reference = context.new_page()
    reference.set_content(PAGE)
    page = context.new_page()
    page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=PAGE))
    try:
        page.goto(url, wait_until="commit")
        steps = reference.evaluate("changes.length")
        for step in range(steps + 1):
            if step:
                reference.mouse.click(90, 130)
                page.mouse.click(90, 130)
            expected = reference.evaluate("""() => Array.from(
              document.querySelectorAll('rect'), node => {
                const r = node.getBoundingClientRect(), d = devicePixelRatio;
                return [r.x*d, r.y*d, r.width*d, r.height*d, r.width*r.height*d*d];
              })""")
            try:
                page.wait_for_function(
                    f"want => JSON.stringify(({READ})()) === JSON.stringify(want)",
                    arg=expected, timeout=12000 if step else 60000, polling=100,
                )
            except Exception:
                print("DPR", dpr, "step", step, "expected", expected, "got", page.evaluate(READ))
                raise
            print("SVG", dpr, step, expected)
    finally:
        context.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        for dpr in (1, 3):
            check(browser, sys.argv[1], dpr)
        browser.close()
