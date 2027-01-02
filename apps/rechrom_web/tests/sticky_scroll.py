"""Exercise compositor scrolling across sticky thresholds in two scroll areas."""
import argparse
import os

from playwright.sync_api import sync_playwright


GUEST = """<!doctype html>
<style>
body { margin:0; height:2400px; background:white }
#panel { height:200px; width:360px; overflow:auto }
.space { height:100px }
.sticky { position:sticky; top:0; height:40px; background:#00cc80 }
#inner { background:#ff1040 }
#tail { height:800px; background:#4060ff }
#marker { height:40px; background:#ddaa00 }
</style>
<div id=panel>
  <div class=space></div><div class=sticky id=inner></div><div id=tail></div>
</div>
<div class=space></div><div class=sticky></div><div id=marker></div>
"""


def check(browser, url, dpr):
    page = browser.new_page(viewport={"width": 960, "height": 640}, device_scale_factor=dpr)
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.route("**/welcome.html", lambda route: route.fulfill(content_type="text/html", body=GUEST))
    page.goto(url, wait_until="commit")
    page.wait_for_function("document.querySelector('output').hidden")

    # Read the visible bands from the submitted canvas, including both
    # edges. A stale translation can leave the correct color at one edge.
    page.evaluate("""() => {
        window.bandRows = () => {
          const ctx = document.querySelector('canvas').getContext('2d');
          const scale = devicePixelRatio, top = 86;
          const column = ctx.getImageData(80*scale, top*scale, 1, (640-top)*scale).data;
          const colors = [0xff1040, 0x00cc80, 0xddaa00];
          const rows = [[], [], []];
          for (let y = 0; y < 640-top; y++) {
            const i = y*scale*4;
            const k = colors.indexOf(column[i]*65536 + column[i+1]*256 + column[i+2]);
            if (k >= 0) rows[k].push(y);
          }
          return rows;
        };
    }""")

    def bands(inner, outer, marker, *, marker_limit=None):
        page.wait_for_function("""([expected, limit]) => {
          const rows = bandRows();
          if (limit !== null && rows[2][0] > limit)
            throw new Error("Idle wheel release accelerated away from the edge");
          return expected.every((y,k) => y === null ? !rows[k].length :
            rows[k].length===40 && rows[k][0]===y && rows[k][39]===y+39);
        }""", arg=[[inner, outer, marker], marker_limit], timeout=10000)

    def scroll(x, dy):
        # Match scroll.py's CSS pixel input across device scale factors.
        page.locator("canvas").dispatch_event("wheel", {
            "clientX": x, "clientY": 220, "deltaY": dy, "deltaMode": 0,
        })

    bands(100, 300, 340)
    # An outward wheel at the top translates the whole guest, including
    # the nested scroller. Verify the displaced frame as well as the return.
    # Two timestamped samples give the last update velocity. Dispatch them
    # together so a slow test driver cannot end the gesture in between.
    page.evaluate("""async () => {
      const canvas = document.querySelector('canvas');
      const wheel = () => new WheelEvent('wheel', {
        clientX: 600, clientY: 220, deltaY: -80, bubbles: true, cancelable: true
      });
      const first = wheel();
      await new Promise(resolve => setTimeout(resolve, 16));
      canvas.dispatchEvent(first);
      canvas.dispatchEvent(wheel());
    }""")
    bands(108, 308, 348)
    bands(100, 300, 340, marker_limit=348)
    scroll(80, 60)
    bands(40, 300, 340)
    scroll(80, 160)
    bands(0, 300, 340)
    scroll(600, 200)
    bands(None, 100, 140)
    scroll(600, 200)
    bands(None, 0, None)
    scroll(600, -500)
    bands(0, 300, 340)
    scroll(80, -300)
    bands(100, 300, 340)

    # Start inside the panel's scroll range so the first drag reaches its
    # own top edge. Catch the return, then pull farther on the same panel.
    cdp = page.context.new_cdp_session(page)
    cdp.send("Emulation.setTouchEmulationEnabled", dict(enabled=True, maxTouchPoints=1))

    def touch(kind, y=None):
        points = [] if y is None else [dict(x=80, y=y, id=1)]
        cdp.send("Input.dispatchTouchEvent", dict(type="touch" + kind, touchPoints=points))

    def positions():
        return page.evaluate("bandRows().map(rows => rows[0])")

    scroll(80, 40)
    bands(60, 300, 340)
    page.wait_for_timeout(180)
    touch("Start", 120)
    for y in (160, 195, 235, 265):
        touch("Move", y)
    page.wait_for_timeout(150)  # Release at rest.
    pulled, outer, marker = positions()
    assert pulled > 100 and (outer, marker) == (300, 340), (pulled, outer, marker)
    touch("End")
    page.wait_for_function("pulled => bandRows()[0][0] < pulled", arg=pulled, timeout=2000)
    touch("Start", 150)
    page.wait_for_timeout(100)
    held, outer, marker = positions()
    assert 100 < held < pulled and (outer, marker) == (300, 340), (held, outer, marker)
    for y in (190, 225, 255):
        touch("Move", y)
    page.wait_for_function("held => bandRows()[0][0] > held", arg=held, timeout=2000)
    continued, outer, marker = positions()
    assert continued > held and (outer, marker) == (300, 340), (held, continued, outer, marker)
    touch("End")
    bands(100, 300, 340)
    assert not errors, errors
    page.close()


# A positioned group with two descendant layers is eligible for paint
# subsequence caching. Its own style stays unchanged as the sticky parent
# acquires and releases a transform (paint_layer_painter.cc:249-253).
NAV = """<!doctype html>
<style>
body { margin:0; height:2400px; background:white }
nav { position:sticky; top:0; width:160px; background:#00cc80 }
.group { position:relative; display:flex; height:40px }
i { display:inline-block; width:40px; height:40px; background:#ff1040 }
i + i { position:relative }
.moved { transform:translateX(200px) }
.cropped { clip-path:inset(0 0 0 60px) }
</style>
<div style="height:100px"></div>
<nav><div class=group><i></i><i></i><i></i></div></nav>
<script>
addEventListener('scroll', () => {
  const nav = document.querySelector('nav');
  nav.classList.toggle('moved', scrollY > 200 && scrollY < 400);
  nav.classList.toggle('cropped', scrollY >= 400);
});
</script>"""


def check_inherited_properties(browser, url, dpr):
    page = browser.new_page(viewport={"width": 960, "height": 640}, device_scale_factor=dpr)
    try:
        page.route("**/welcome.html", lambda route: route.fulfill(content_type="text/html", body=NAV))
        page.goto(url, wait_until="commit")
        page.wait_for_function("document.querySelector('output').hidden")

        def pixels(y, expected):
            # Sample normal content, a positioned child and the background
            # at both locations, including where cached content must vanish.
            page.wait_for_function("""([y, expected]) => {
              const ctx = document.querySelector('canvas').getContext('2d');
              const scale = devicePixelRatio;
              return [30,90,140,230,290,340].every((x,i) => {
                const [r,g,b] = ctx.getImageData(x*scale, (86+y)*scale, 1, 1).data;
                return (r<<16 | g<<8 | b) === expected[i];
              });
            }""", arg=[y, expected], timeout=10000)

        def wheel(dy):
            page.locator("canvas").dispatch_event("wheel", {
                "clientX": 600, "clientY": 220, "deltaY": dy, "deltaMode": 0,
            })

        group = [0xff1040, 0xff1040, 0x00cc80]
        empty = [0xffffff] * 3
        pixels(120, group + empty)
        wheel(300)
        pixels(20, empty + group)
        wheel(-150)
        pixels(20, group + empty)
        # Change only clip-path. A simultaneous transform change would
        # already schedule a paint-property update and mask a missing one.
        wheel(350)
        pixels(20, [0xffffff, 0xff1040, 0x00cc80] + empty)
        wheel(-350)
        pixels(20, group + empty)
    finally:
        page.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url")
    parser.add_argument("--chromium", default=os.environ.get("CHROMIUM"))
    args = parser.parse_args()
    with sync_playwright() as pw:
        chromium = pw.chromium.launch(executable_path=args.chromium)
        try:
            for scale in (1, 2):
                check(chromium, args.url, scale)
                check_inherited_properties(chromium, args.url, scale)
                print(f"Sticky scroll at {scale}x passed")
        finally:
            chromium.close()
