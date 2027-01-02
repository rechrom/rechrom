"""Compare animation timing with Chromium and verify painting during animation (--full-web-api)."""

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


# Querying computed styles still samples the document timeline while cc
# owns both properties. The two values must describe the same instant.
TRANSITIONS = """<!doctype html>
<style>
body { margin: 0 }
#target {
  width: 80px; height: 80px; background: green;
  transform: translate3d(0px,0px,0px); opacity: 1;
  transition: transform .6s linear, opacity .6s linear;
}
#target.move { transform: translate3d(300px,0px,0px); opacity: .4 }
</style>
<div id="target"></div>
<script>
const target = document.getElementById('target');
const events = {transform: [], opacity: []};
const points = [];
function sample() {
  points.push([+getComputedStyle(target).opacity, target.getBoundingClientRect().left]);
}
for (const type of ['transitionrun','transitionstart','transitionend','transitioncancel']) {
  target.addEventListener(type, event => {
    events[event.propertyName].push([type, event.elapsedTime]);
    if (event.propertyName === 'transform' && type === 'transitionstart')
      setTimeout(sample, 250);
    if (events.transform.length === 3 && events.opacity.length === 3) {
      sample();
      fetch('/samples?' + encodeURIComponent(JSON.stringify([points, events])));
    }
  });
}
setTimeout(() => {
  sample();
  target.classList.add('move');
  sample();
}, 300);
</script>"""


# Check the painted text, since a computed style read alone can already
# have the new color while a deferred transform keeps the old drawing.
MIXED_PAINT = """<!doctype html><style>
body { margin:0; font:48px/64px monospace; color:blue }
@keyframes slide { to { transform:translateX(200px) } }
div { width:20px; height:20px; background:black; will-change:transform;
      animation:slide .5s linear infinite alternate }
</style>
<span id=label style="color:red">MMM</span><div></div>
<script>
requestAnimationFrame(() => setTimeout(() => {
  document.getElementById('label').style.color = '';
}, 1000));
</script>"""


def check_paint_during_animation(browser, host):
    page = browser.new_page(viewport={"width": 800, "height": 460})
    page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=MIXED_PAINT))
    try:
        page.goto(host, wait_until="commit")
        for channel in (0, 2):
            page.wait_for_function("""channel => {
              const ctx = document.querySelector('canvas')?.getContext('2d');
              if (!ctx) return false;
              const {data} = ctx.getImageData(0, 85, 150, 64);
              let ink = 0;
              for (let i = 0; i < data.length; i += 4)
                if (data[i + channel] - data[i + 2 - channel] > 128) ++ink;
              return ink > 100;
            }""", arg=channel, timeout=60000 if channel == 0 else 5000)
    finally:
        page.close()


def check_transitions(rows):
    points, events = rows
    assert len(points) == 4, rows
    assert points[:2] == [[1, 0], [1, 0]] and points[-1] == [.4, 300], rows
    opacity, left = points[2]
    assert 0 < left < 300 and abs((1 - opacity) * 500 - left) < .1, rows
    for sequence in events.values():
        assert sequence == [["transitionrun", 0], ["transitionstart", 0],
                            ["transitionend", .6]], rows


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
            transitions = samples(browser, TRANSITIONS, target)
            print(target or "Chromium", transitions)
            check_transitions(transitions)
        expected = samples(browser, RETARGET)
        actual = samples(browser, RETARGET, host)
        assert expected[0] == 250 and len(set(expected[2:])) == 5, expected
        assert actual == expected, (actual, expected)
        print("Animation timing and timeline change match Chromium", browser.version)
        check_paint_during_animation(browser, host)
        print("Text repainted during a transform animation")
        browser.close()
