"""Check a range thumb's offset and its host's selected track across live writes."""

import os
import sys

from playwright.sync_api import sync_playwright


PAGE = """<!doctype html><style>
body { margin: 0 }
div { width: 200px; height: 30px; background: #9b21c2 }
input { display: block; width: 200px; margin: 0; height: 20px; accent-color: #e01e4a }
.custom { appearance: none }
.custom::-webkit-slider-runnable-track { height: 20px; background: #142c56 }
.custom::-webkit-slider-thumb { appearance: none; width: 20px; height: 20px; background: #00b474 }
</style><div></div><input type="range" class="custom" value="25" max="100">
<script>
const slider = document.querySelector('input');
let step = 0;
document.querySelector('div').onclick = () => {
  switch (++step) {
    case 1: slider.setAttribute('value','50'); break;
    case 2: slider.value = 75; break;
    case 3: slider.max = 150; break;
    case 4: slider.value = 30; break;
    case 5: slider.dir = 'rtl'; break;
    case 6: slider.dir = 'ltr'; slider.className = ''; break;
    case 7: slider.value = 120; break;
    case 8: slider.type = 'text'; slider.type = 'range';
            slider.className = 'custom'; slider.value = 0; break;
  }
};
</script>"""


def check(browser, url):
    page = browser.new_page(viewport={"width": 800, "height": 500})
    page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=PAGE))
    try:
        page.goto(url, wait_until="commit")
        # Thumb left edge. Native thumbs are 16px wide, custom thumbs are 20px.
        cases = [(45, False), (90, False), (135, False), (90, False),
                 (36, False), (144, False), (37, True), (147, True), (0, False)]
        for step, case in enumerate(cases):
            top = page.wait_for_function("""([left, native]) => {
              const ctx = document.querySelector('canvas')?.getContext('2d');
              if (!ctx) return;
              const {data} = ctx.getImageData(0, 0, 200, 400);
              const rgb = i => (data[i] << 16) | (data[i+1] << 8) | data[i+2];
              for (let y = 0; y < 350; y++) {
                if (rgb(y*800) !== 0x9b21c2) continue;
                for (let x = 0; x < 200; x++) {
                  const pixel = rgb((y+40)*800 + x*4);
                  if (native) {
                    // Avoid the rounded and antialiased edges.
                    if (x >= 3 && x < left+15 && x !== left && pixel !== 0xe01e4a) return;
                    if (x >= left+16 && x < 197 && pixel !== 0xefefef) return;
                  } else {
                    const thumb = x >= left && x < left+20;
                    if (pixel !== (thumb ? 0x00b474 : 0x142c56)) return;
                  }
                }
                return y + 15;
              }
            }""", arg=case, timeout=60000 if step == 0 else 5000).json_value()
            print("Range thumb", case)
            if step + 1 < len(cases):
                page.mouse.click(100, top)
    finally:
        page.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        check(browser, sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8080/")
        browser.close()
