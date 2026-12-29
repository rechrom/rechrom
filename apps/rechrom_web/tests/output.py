"""Measure large Canvas updates from the local browser-in-browser example.

Count host animation frames that received a new, large image. Multiple
rectangles for the same refresh count once. This measures Canvas delivery,
not monitor scanout. Do not read back pixels inside the timing loop.
"""
import argparse
import os

from playwright.sync_api import TimeoutError as PlaywrightTimeoutError, sync_playwright


GUEST = """<!doctype html><meta charset="utf-8">
<style>
body { margin:0; overflow:hidden; background:#ed194b }
#plane { position:absolute; left:-20vw; width:120vw; height:100vh;
         background:linear-gradient(90deg,#034576,#e6a123) }
</style>
<div id="plane"></div>
<script>
const plane = document.getElementById('plane');
const mode = 'MODE';
if (mode === 'color') plane.style.display = 'none';
let frame = 0;
function animate() {
  frame = (frame + 1) % 32;
  if (mode === 'color')
    document.body.style.backgroundColor = 'rgb(' + (frame * 7) + ',105,185)';
  else
    plane.style.transform = 'translateX(' + (frame * 5) + 'px)';
  requestAnimationFrame(animate);
}
requestAnimationFrame(animate);
</script>"""


PROBE = """{
  const context = CanvasRenderingContext2D.prototype;
  const draw = context.putImageData;
  const samples = window.largeFrames = [];
  window.maxImageRows = 0;
  const colors = window.warmupColors = new Set();
  let changed = false, area = 0, center;
  context.putImageData = function(...args) {
    const result = draw.apply(this, args);
    if (this.canvas === document.querySelector('canvas')) {
      // All strips of one presentation are written in the same worker-message task.
      if (!area) queueMicrotask(() => {
        if (area >= this.canvas.width * this.canvas.height * 0.75) {
          changed = true;
          if (center !== undefined) colors.add(center);
        }
        area = 0;
        center = undefined;
      });
      const [image, dx, dy, left = 0, top = 0, w = image.width, h = image.height] = args;
      window.maxImageRows = Math.max(window.maxImageRows, image.height);
      area += w * h;
      // Read the center before the next strip reuses this ImageData.
      if (colors.size < 4) {
        const x = Math.floor(this.canvas.width / 2) - dx;
        const y = Math.floor(this.canvas.height / 2) - dy;
        if (x >= left && x < left + w && y >= top && y < top + h)
          center = image.data[(y * image.width + x) * 4];
      }
    }
    return result;
  };
  requestAnimationFrame(function sample(t) {
    if (changed) samples.push(t);
    changed = false;
    requestAnimationFrame(sample);
  });
}"""


def benchmark(browser, url, dpr, mode, seconds):
    page = browser.new_page(viewport={"width": 960, "height": 640}, device_scale_factor=dpr)
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.on("console", lambda m: errors.append(m.text) if m.type == "error" else None)
    page.add_init_script(PROBE)
    page.route("**/welcome.html", lambda route: route.fulfill(
        content_type="text/html;charset=utf-8", body=GUEST.replace("MODE", mode)))
    try:
        page.goto(url, wait_until="commit")
        try:
            page.wait_for_function(
                "document.querySelector('output')?.hidden && warmupColors.size >= 4 && largeFrames.length >= 5"
            )
        except PlaywrightTimeoutError as exc:
            state = page.evaluate("({frames:largeFrames.length, colors:[...warmupColors]})")
            raise RuntimeError(f"{mode} {dpr}x failed to warm up: {state}, {errors}") from exc
        assert page.evaluate("0 < maxImageRows && maxImageRows <= 512"), "Unbounded ImageData staging"
        page.wait_for_timeout(1000)
        result = page.evaluate("""async ms => {
          const start = performance.now();
          await new Promise(resolve => setTimeout(resolve, ms));
          const end = performance.now();
          const times = largeFrames.filter(t => t >= start && t < end);
          const intervals = times.slice(1).map((t,i) => t-times[i]).sort((a,b) => a-b);
          return { fps:times.length * 1000 / (end-start), count:times.length,
                   p95:intervals[Math.floor(intervals.length*0.95)] };
        }""", seconds * 1000)
        assert result["count"] > 1, "Large updates stalled"
        if mode == "color":
            # A backend can accept every upload while its compositor displays
            # a blank surface. Sample the guest after the timing loop.
            clip = {"x": 475, "y": 315, "width": 10, "height": 10}
            first = page.screenshot(clip=clip)
            for _ in range(4):
                page.wait_for_timeout(90)
                if page.screenshot(clip=clip) != first:
                    break
            else:
                raise AssertionError("Submitted colors did not reach the display")
        assert not errors, errors
        print(f"{mode} {dpr}x  {result['fps']:.1f} FPS  p95 {result['p95']:.1f} ms", flush=True)
    finally:
        page.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url", nargs="?", default="http://127.0.0.1:8080/")
    parser.add_argument("--chromium", default=os.environ.get("CHROMIUM"))
    parser.add_argument("--seconds", type=float, default=5)
    args = parser.parse_args()
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=args.chromium)
        try:
            for dpr in (1, 2):
                for mode in ("color", "gradient"):
                    benchmark(browser, args.url, dpr, mode, args.seconds)
        finally:
            browser.close()


if __name__ == "__main__":
    main()
