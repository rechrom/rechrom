"""Measure touch scrolling separately from CSS transition playback in WebWasm.

A strip moves with the document. Sample its color from the ImageData the SDK
already submits, once per host refresh. A stationary page animating a progress
bar must not score as a scrolling frame. These are not panel refresh rates.
"""

import argparse
import json
import os

from playwright.sync_api import sync_playwright


GUEST = """<!doctype html><meta charset="utf-8">
<style>
body { margin: 0; font: 16px sans-serif; background: #fafafa }
article { position: relative; padding: 18px 24px }
article::before { content: ""; position: absolute; inset: 0 auto 0 0;
                  width: 16px; background: linear-gradient(#0026ad, #ff26ad) }
figure { height: 148px; margin: 0 0 12px; background: #b0d5d6 }
article:nth-child(odd) figure { background: #c9c5e2 }
#bar { position: fixed; top: 0; left: 24px; width: 96px; height: 12px;
       background: #d34334; transform: translateX(0);
       transition: transform 650ms linear, width 650ms linear }
.transform #bar.active { transform: translateX(210px) }
.width #bar.active { width: 306px }
</style>
<body class="MODE">
<main>ROWS</main><div id="bar"></div>
<script>
const bar = document.getElementById('bar');
bar.addEventListener('transitionend', e => fetch('/ended/' + e.propertyName), {once:true});
window.scrollTo(0, 140);
setInterval(() => bar.classList.toggle('active'), 750);
fetch('/ready');
</script>"""


MOUNT = """async html => {
  const canvas = document.querySelector('canvas');
  const ctx = CanvasRenderingContext2D.prototype, put = ctx.putImageData;
  window.samples = [];
  window.ended = [];
  let color = null, previous = null;
  ctx.putImageData = function(image, dx, dy, ...rect) {
    const result = put.call(this, image, dx, dy, ...rect);
    if (this.canvas !== canvas) return result;
    const [left = 0, top = 0, w = image.width, h = image.height] = rect;
    const x = Math.floor(8 * devicePixelRatio) - dx;
    const y = Math.floor(canvas.height / 2) - dy;
    if (x >= left && x < left + w && y >= top && y < top + h) {
      const i = 4 * (image.width * y + x);
      const data = image.data;
      // Ignore the initial surface and blank tiles.
      if (data[i+1] === 38 && data[i+2] === 173) color = data[i];
    }
    return result;
  };
  requestAnimationFrame(function sample(t) {
    if (previous !== color) samples.push([t, color]);
    previous = color;
    requestAnimationFrame(sample);
  });
  canvas.addEventListener('pointerdown', e => {
    if (e.pointerType === 'touch') window.contact = e.pointerId;
  });
  const {createBrowser} = await import('./rechrom/rechrom.js');
  const transport = { async start({url}) {
    const path = new URL(url).pathname;
    if (path === '/') return new Response(html, {headers: {'Content-Type':'text/html'}});
    if (path === '/ready') window.ready = true;
    if (path.startsWith('/ended/')) ended.push(path.slice(7));
    return new Response(null, {status:204});
  }};
  window.app = await createBrowser({canvas, mainThreadPolicy:2, transport,
                                    url:'https://scroll.test/'});
}"""


# Use the contact captured by a real pointerdown, like touch_timing.py.
# Dispatch the moves in the host instead of timing each one over CDP.
MOVE = """async legs => {
  const canvas = document.querySelector('canvas');
  const start = performance.now(), times = [];
  let pulses = 0, done = false;
  requestAnimationFrame(function count() {
    if (!done) { pulses++; requestAnimationFrame(count); }
  });
  for (let i = 1; i <= legs * 45; i++) {
    const wait = start + i * 1000 / 60 - performance.now();
    if (wait > 0) await new Promise(resolve => setTimeout(resolve, wait));
    const y = 570 - 390 * (1 - Math.abs((i % 90) / 45 - 1));
    times.push(performance.now() - start);
    canvas.dispatchEvent(new PointerEvent('pointermove', {
      pointerId:contact, pointerType:'touch', isPrimary:true,
      bubbles:true, cancelable:true, buttons:1, button:-1,
      clientX:193, clientY:y, pressure:.5, width:12, height:12
    }));
  }
  done = true;
  const ms = performance.now() - start;
  const changes = samples.filter(([t]) => t >= start && t < start + ms)
                         .map(([t, r]) => [t - start, r]);
  return {ms, pulses, times, changes, ended};
}"""


def measure(browser, url, mode, dpr, legs):
    page = browser.new_page(viewport={"width": 393, "height": 659},
                            device_scale_factor=dpr, has_touch=True, is_mobile=True)
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.route(url, lambda route: route.fulfill(
        content_type="text/html",
        headers={"Cross-Origin-Opener-Policy": "same-origin",
                 "Cross-Origin-Embedder-Policy": "require-corp"},
        body='<!doctype html><meta name="viewport" content="width=device-width,initial-scale=1">'
             '<style>body{margin:0}canvas{display:block;width:100vw;height:100vh}</style><canvas></canvas>'))
    try:
        page.goto(url)
        rows = "".join(f"<article><figure></figure>Item {i}</article>" for i in range(20))
        page.evaluate(MOUNT, GUEST.replace("MODE", mode).replace("ROWS", rows))
        page.wait_for_function("window.ready && samples.length", timeout=60000)
        page.wait_for_timeout(2400)
        idle = page.evaluate("samples.length")
        page.wait_for_timeout(900)
        assert page.evaluate("samples.length") == idle, "Stationary page counted as motion"
        cdp = page.context.new_cdp_session(page)
        cdp.send("Input.dispatchTouchEvent", dict(type="touchStart", touchPoints=[
            dict(x=193, y=570, radiusX=6, radiusY=6, force=.5)]))
        page.wait_for_function("window.contact !== undefined")
        row = page.evaluate(MOVE, legs)
        cdp.send("Input.dispatchTouchEvent", dict(type="touchEnd", touchPoints=[]))
        assert not errors, errors
        assert row["ended"] == ([] if mode == "plain" else [mode]), row["ended"]
        changes = [t for t, color in row["changes"]]
        assert len(changes) >= 2, "No scrolling detected"
        gaps = sorted(b - a for a, b in zip(changes, changes[1:]))
        ms = row["ms"]
        return dict(row, mode=mode, dpr=dpr, url=url, rate=len(changes) * 1000 / ms,
                    hostHz=row["pulses"] * 1000 / ms, p95=gaps[int(len(gaps) * .95)],
                    maxGap=max(changes[0], gaps[-1], ms - changes[-1]))
    finally:
        page.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("urls", nargs="+", help="Local WebWasm example roots, ending in /")
    parser.add_argument("--chromium", default=os.environ.get("CHROMIUM"))
    parser.add_argument("--dpr", type=int, choices=[1, 2, 3], default=3)
    parser.add_argument("--cycles", type=int, default=4, help="Round trips per mode")
    parser.add_argument("--output", type=argparse.FileType("w"))
    args = parser.parse_args()
    if args.cycles <= 0:
        parser.error("--cycles must be positive")
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=args.chromium)
        for url in args.urls:
            for mode in ("plain", "transform", "width"):
                row = measure(browser, url.rstrip("/") + "/", mode, args.dpr, 2 * args.cycles)
                print(f"{url} {mode}: {row['rate']:.2f} scroll updates/s, "
                      f"p95 {row['p95']:.1f} ms, longest {row['maxGap']:.1f} ms", flush=True)
                if args.output:
                    print(json.dumps(row), file=args.output, flush=True)
        browser.close()


if __name__ == "__main__":
    main()
