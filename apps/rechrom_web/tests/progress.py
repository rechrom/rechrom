"""Check the progress UA shadow tree, including switches to native painting."""

import os
import sys

from playwright.sync_api import sync_playwright


PAGE = """<!doctype html><style>
body { margin: 0 }
div { width: 200px; height: 30px; background: #9b21c2 }
progress { display: block; width: 200px; height: 20px; accent-color: #e01e4a }
progress::-webkit-progress-bar { background: #142c56 }
progress::-webkit-progress-value { background: #00b474 }
</style><div></div><progress value="25" max="100" style="appearance:none">fallback</progress>
<script>
const bar = document.querySelector('progress');
let step = 0;
document.querySelector('div').onclick = () => {
  switch (++step) {
    case 1: bar.max = 50; break;
    case 2: bar.value = 40; break;
    case 3: bar.style.appearance = 'auto'; break;
    case 4: bar.style.background = 'red'; break;
    case 5: bar.style.background = ''; break;
    case 6: bar.value = 10; break;
    case 7: bar.dir = 'rtl'; break;
    case 8: bar.style.appearance = 'none'; bar.value = 0; break;
  }
};
</script>"""


def check(browser, url):
    page = browser.new_page(viewport={"width": 800, "height": 500})
    page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=PAGE))
    try:
        page.goto(url, wait_until="commit")
        # (filled pixels, native theme, right-to-left)
        cases = [
            (50, False, False), (100, False, False), (160, False, False),
            (160, True, False), (160, False, False), (160, True, False),
            (40, True, False), (40, True, True), (0, False, True),
        ]
        for step, case in enumerate(cases):
            # Locate the marker independently of the outer toolbar height.
            # With native appearance neither author pseudo may be visible.
            top = page.wait_for_function("""([width, native, rtl]) => {
              const ctx = document.querySelector('canvas')?.getContext('2d');
              if (!ctx) return;
              const {data} = ctx.getImageData(0, 0, 200, 400);
              const rgb = i => (data[i] << 16) | (data[i+1] << 8) | data[i+2];
              for (let y = 0; y < 350; y++) {
                if (rgb(y*800) !== 0x9b21c2) continue;
                for (let x = 0; x < 200; x++) {
                  const pixel = rgb((y+40)*800 + x*4);
                  const filled = (rtl ? 199-x : x) < width;
                  if (native) {
                    // The rounded border antialiases the two ends.
                    if (x >= 6 && x < 194 && (pixel === 0xe01e4a) !== filled) return;
                    if (pixel === 0x00b474 || pixel === 0x142c56) return;
                  } else if (pixel !== (filled ? 0x00b474 : 0x142c56)) return;
                }
                return y + 15;
              }
            }""", arg=case, timeout=60000 if step == 0 else 5000).json_value()
            print("Progress fill", case)
            if step + 1 < len(cases):
                page.mouse.click(100, top)
    finally:
        page.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        check(browser, sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8080/")
        browser.close()
