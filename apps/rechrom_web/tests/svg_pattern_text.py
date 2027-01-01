"""Check SVG text, tiling, and composited and main-thread transforms on Web."""

import os
import sys

from playwright.sync_api import sync_playwright


PAGE = """<!doctype html><meta charset="utf-8"><style>
body { margin: 0; background: white }
/* Hold the target value while the animations are still running. */
@keyframes turn { from { transform: rotate(0deg) } 5%, to { transform: rotate(90deg) } }
@keyframes slide { from { transform: translateX(0%) } 5%, to { transform: translateX(100%) } }
@keyframes move { from { transform: translateX(0px) } 5%, to { transform: translateX(30px) } }
.move { animation: move 10s linear infinite; fill: red }
#turn, #slide { transform-box: fill-box; transform-origin: 50% 50%; fill: red }
#turn { animation: turn 10s linear infinite }
#slide { animation: slide 10s linear infinite }
</style><svg width="640" height="280">
<defs><pattern id="p" patternUnits="userSpaceOnUse" width="320" height="96">
<text x="20" y="64" font-family="sans-serif" font-size="38" fill="#24a855">表格 Main 123</text>
</pattern></defs>
<rect width="640" height="200" fill="url(#p)"/>
<text transform="translate(120 300)" fill="#1640db" font-size="38"
      font-family="sans-serif"><tspan x="-60" y="-44">Text</tspan></text>
<g id="turn"><rect x="310" y="220" width="40" height="16"/></g>
<g id="slide"><rect x="430" y="220" width="36" height="16"/></g>
<defs><rect id="box" width="14" height="10"/></defs>
<use class="move" x="498" y="220" href="#box"/>
<svg class="move" x="530" y="220" width="40" height="40" viewBox="0 0 80 80"
     style="float: left"><rect width="32" height="20"/></svg>
<g class="move"><rect x="570" y="220" width="14" height="10"
      vector-effect="non-scaling-stroke" stroke="red" stroke-width="2"/></g>
</svg>"""


def check(browser, url):
    page = browser.new_page(viewport={"width": 800, "height": 460})
    page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=PAGE))
    try:
        page.goto(url, wait_until="commit")
        # Locate green ink in the first and last part of the run in both
        # columns, without assuming a particular CJK fallback or toolbar height.
        result = page.wait_for_function("""() => {
          const error = document.body.innerText.match(/RuntimeError:.*/);
          if (error) return error[0];
          const ctx = document.querySelector('canvas')?.getContext('2d');
          if (!ctx) return;
          const {data} = ctx.getImageData(0, 0, 640, 380);
          const coverage = Array(10).fill(0);
          for (let i=0; i<data.length; i+=4) {
            const x = (i / 4) % 640;
            // The blue tspan starts outside the viewport. Its parent text
            // translates it to (60, 256) once, below the pattern.
            if (i >= 210 * 640 * 4 && x >= 60 && x < 150 &&
                data[i+2] - data[i+1] > 96 && data[i+2] - data[i] > 128) coverage[4]++;
            // Rotation about (330,228) leaves a 16px column. The second
            // group translates by its own 36px width. Neither uses the
            // viewport width or the anonymous layout fragment's origin.
            if (data[i] - data[i+1] > 160 && data[i] - data[i+2] > 160) {
              if (x >= 322 && x < 338) coverage[5]++;
              if (x >= 466 && x < 502) coverage[6]++;
              // Main-thread curves keep the use offset, the nested viewport
              // scale and translation, and the non-scaling stroke.
              if (x >= 528 && x < 542) coverage[7]++;
              if (x >= 560 && x < 576) coverage[8]++;
              if (x >= 599 && x < 615) coverage[9]++;
            }
            if (data[i+1] - data[i] < 64 || data[i+1] - data[i+2] < 32) continue;
            const local = x % 320;
            if (local < 20 || (local > 60 && local < 135)) continue;
            coverage[(x >= 320 ? 2 : 0) + (local >= 135 ? 1 : 0)]++;
          }
          if (coverage.slice(0, 5).every(n => n > 50) &&
              coverage[5] === 16 * 40 && coverage[6] === 36 * 16 &&
              coverage[7] === 14 * 10 && coverage[8] === 16 * 10 &&
              coverage[9] === 16 * 12) return coverage;
        }""", timeout=60000).json_value()
        assert isinstance(result, list), result
        print("SVG pattern, text and animated transform coverage", result)
    finally:
        page.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        check(browser, sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8080/")
        browser.close()
