"""Check SVG text transforms, system glyphs and repeated pattern tiles on Web."""

import os
import sys

from playwright.sync_api import sync_playwright


PAGE = """<!doctype html><meta charset="utf-8"><style>
body { margin: 0; background: white }
</style><svg width="640" height="280">
<defs><pattern id="p" patternUnits="userSpaceOnUse" width="320" height="96">
<text x="20" y="64" font-family="sans-serif" font-size="38" fill="#24a855">表格 Main 123</text>
</pattern></defs>
<rect width="640" height="200" fill="url(#p)"/>
<text transform="translate(120 300)" fill="#1640db" font-size="38"
      font-family="sans-serif"><tspan x="-60" y="-44">Text</tspan></text>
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
          const coverage = [0, 0, 0, 0, 0];
          for (let i=0; i<data.length; i+=4) {
            const x = (i / 4) % 640;
            // The blue tspan starts outside the viewport. Its parent text
            // translates it to (60, 256) once, below the pattern.
            if (i >= 210 * 640 * 4 && x >= 60 && x < 150 &&
                data[i+2] - data[i+1] > 96 && data[i+2] - data[i] > 128) coverage[4]++;
            if (data[i+1] - data[i] < 64 || data[i+1] - data[i+2] < 32) continue;
            const local = x % 320;
            if (local < 20 || (local > 60 && local < 135)) continue;
            coverage[(x >= 320 ? 2 : 0) + (local >= 135 ? 1 : 0)]++;
          }
          if (coverage.every(n => n > 50)) return coverage;
        }""", timeout=60000).json_value()
        assert isinstance(result, list), result
        print("SVG pattern and translated text ink coverage", result)
    finally:
        page.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        check(browser, sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8080/")
        browser.close()
