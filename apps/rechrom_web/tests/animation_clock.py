"""Compare document clock and CSS effect reads against Chromium (--full-web-api)."""

import os
import sys

from playwright.sync_api import sync_playwright

from scroll_timelines import samples


PAGE = """<!doctype html>
<style>
@keyframes fade { from { opacity: 0 } to { opacity: 1 } }
#target { width: 40px; height: 40px; background: green; animation: fade 30s linear both }
</style>
<div id="target"></div>
<script>
const target = document.getElementById('target');
const result = [];
function read() {
  const time = document.timeline.currentTime;
  const opacity = +getComputedStyle(target).opacity;
  const effect = target.getAnimations()[0];
  return [time, opacity, effect.currentTime, effect.startTime];
}
function sample() {
  const first = read();
  // Exceed two approximate frame intervals without returning to the event loop.
  const start = performance.now();
  while (performance.now() - start < 42) {}
  const second = read();
  Promise.resolve().then(() => {
    result.push([first, second, read()]);
    if (result.length === 2)
      fetch('/samples?' + encodeURIComponent(JSON.stringify(result)));
    else
      setTimeout(sample, 250);
  });
}
target.addEventListener('animationstart', () => setTimeout(sample, 250), {once:true});
</script>"""

# A finished animation on the document timeline can become a scroll
# animation. Its old end hold must not override the new timeline.
RETARGET = """<!doctype html>
<style>
body { height: 2300px; margin: 0 }
@keyframes shift { from { margin-left: 0 } to { margin-left: 100px } }
#probe { height: 12px; width: 30px; animation: shift .25s linear both }
#probe.scroll {
  animation-duration: auto;
  animation-timeline: scroll(block root);
  animation-range: 0px 100px;
}
</style>
<div id="probe"></div>
<script>
const el = document.getElementById('probe');
el.addEventListener('animationend', async () => {
  const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
  await frame();
  await frame();
  const margin = () => getComputedStyle(el).marginLeft;
  const result = [el.getAnimations()[0].currentTime, margin()];
  el.classList.add('scroll');
  for (const y of [10, 40, 75, 95, 25]) {
    scrollTo(0, y);
    await frame();
    await frame();
    result.push(margin());
  }
  fetch('/samples?' + encodeURIComponent(JSON.stringify(result)));
}, {once:true});
</script>"""


def check(rows):
    assert len(rows) == 2, rows
    for first, second, checkpoint in rows:
        assert first == second == checkpoint, rows
        time, opacity, current, start = first
        assert abs(current - (time - start)) < 1, rows
        assert abs(opacity * 30000 - current) < 1, rows
    assert rows[0][0][2] < rows[1][0][2], rows


if __name__ == "__main__":
    host = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8080/"
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        for target in (None, host):
            rows = samples(browser, PAGE, target)
            print(target or "Chromium", rows)
            check(rows)
        expected = samples(browser, RETARGET)
        actual = samples(browser, RETARGET, host)
        assert expected[0] == 250 and len(set(expected[2:])) == 5, expected
        assert actual == expected, (actual, expected)
        print("Animation timing and timeline change match Chromium", browser.version)
        browser.close()
