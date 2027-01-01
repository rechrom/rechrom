"""Check border-shape paint, clipping and ink overflow in the WebWasm demo."""

import os
import sys

from playwright.sync_api import sync_playwright


PAGE = """<!doctype html><style>
body { margin: 0; background: white }
div { position: absolute; top: 70px; left: 60px; width: 120px; height: 120px;
      box-sizing: border-box; background: #ffda42; border: 8px solid #004ace }
#disk { border-shape: circle(48px) }
#ring { left: 260px; border-shape: circle(60px) border-box circle(32px) border-box }
#diamond { left: 460px; border-shape: polygon(50% -20%,120% 50%,50% 120%,-20% 50%) }
</style><div id="disk"></div><div id="ring"></div><div id="diamond"></div>"""

# Interior pixels away from edges, sampled against Chromium at DPR 1.
YELLOW, BLUE, WHITE = [255, 218, 66], [0, 74, 206], [255, 255, 255]
PROBES = [
    [70, 80, WHITE], [120, 130, YELLOW], [120, 82, BLUE],
    [320, 130, YELLOW], [365, 130, BLUE],
    [520, 50, BLUE], [520, 130, YELLOW],
]


def main(host):
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        page = browser.new_page(viewport={"width": 800, "height": 600}, device_scale_factor=1)
        page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=PAGE))
        page.goto(host, wait_until="commit")
        page.wait_for_function("""probes => {
            const ctx = document.querySelector("canvas")?.getContext("2d");
            return ctx && probes.every(([x, y, rgb]) => {
                const pixel = ctx.getImageData(x, y + 86, 1, 1).data;
                return rgb.every((c, i) => c === pixel[i]);
            });
        }""", arg=PROBES, timeout=30000)
        print("Border shape fill, hole and overflowing stroke match Chromium")
        browser.close()


if __name__ == "__main__":
    main(sys.argv[1])
