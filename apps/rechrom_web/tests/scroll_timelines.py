"""Compare CSS scroll-driven animation samples in Chromium and the Web build."""
import json
import os
import sys
from urllib.parse import unquote, urlsplit

from playwright.sync_api import sync_playwright


ORIGIN = "https://timeline.test/"
PAGE = """<!doctype html>
<style>
html { overflow-anchor: none }
body { margin: 0; height: 2000px }
@keyframes pad { from { padding: var(--a, 4px) 6px } to { padding: var(--b) 6px } }
@keyframes shift { from { margin-left: 0px } to { margin-left: 100px } }
@keyframes bend { 0% { margin-top: 0px } 50% { margin-top: 80px } 100% { margin-top: 100px } }
#bar {
  --b: 12px;
  animation: pad linear forwards, bend both;
  animation-timeline: scroll(block root);
  animation-range: 0px 100px;
}
#box { overflow: auto; height: 100px }
#inner { height: 500px; animation: shift linear; animation-timeline: scroll(y nearest) }
#rtl { overflow: auto; width: 100px; direction: rtl; animation: shift linear both;
       animation-timeline: scroll(inline self); animation-range: 25% 75% }
#wide { width: 500px; height: 8px }
</style>
<div id=bar></div><div id=box><div id=inner></div></div><div id=rtl><div id=wide></div></div>
<script>
const bar = document.querySelector('#bar'), box = document.querySelector('#box');
const inner = document.querySelector('#inner'), rtl = document.querySelector('#rtl');
async function run() {
  const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
  await frame();
  const result = [];
  for (const [index, y] of [0, 25, 50, 50, 75, 100, 200, 0].entries()) {
    if (index === 3) bar.style.setProperty('--b', '20px');
    scrollTo(0, y);
    box.scrollTop = y * 4;
    rtl.scrollLeft = -y * 4;
    await frame();
    await frame();
    const style = getComputedStyle(bar);
    result.push([scrollY, style.getPropertyValue('animation-timeline'),
      style.getPropertyValue('animation-range'), style.paddingTop, style.marginTop,
      bar.offsetHeight, getComputedStyle(inner).marginLeft, getComputedStyle(rtl).marginLeft]);
  }
  fetch('/samples?' + encodeURIComponent(JSON.stringify(result)));
}
run();
</script>"""


ANCHORED_PAGE = """<!doctype html>
<style>
body { margin: 0; height: 1500px }
@keyframes grow { from { padding: 4px 6px } to { padding: var(--large) 6px } }
#bar { --large: 12px; position: sticky; top: 0; animation: grow linear forwards;
       animation-timeline: scroll(root); animation-range: 0px 100px }
#box { height: 100px; overflow: auto }
#inner { height: 500px }
</style>
<div id=bar></div><div id=box><div id=inner></div></div>
<script>
async function run() {
  const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
  const bar = document.querySelector('#bar'), box = document.querySelector('#box');
  const result = [];
  for (const change of [
    () => {},
    () => { scrollTo(0, 50); box.scrollTop = 100; },
    () => bar.style.setProperty('--large', '20px'),
    () => { scrollTo(0, 150); box.scrollTop = 400; },
    () => { scrollTo(0, 0); box.scrollTop = 0; },
  ]) {
    change();
    // The sticky bar changes the offset again during the layout retry.
    for (let n = 0; n < 5; ++n) await frame();
    result.push([scrollY, getComputedStyle(bar).paddingTop, box.scrollTop]);
  }
  fetch('/samples?' + encodeURIComponent(JSON.stringify(result)));
}
run();
</script>"""


WRITING_MODES_PAGE = """<!doctype html>
<style>
body { margin: 0; display: flex }
section { width: 140px; height: 160px; overflow: auto; flex-shrink: 0 }
.before { block-size: 300px }
.anchor { block-size: 60px; background: yellow }
.after { block-size: 1200px }
</style>
<body>
<script>
async function run() {
  const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
  const result = [], boxes = [];
  for (const mode of ['horizontal-tb', 'vertical-rl', 'vertical-lr', 'sideways-rl', 'sideways-lr']) {
    const box = document.createElement('section');
    box.style.writingMode = mode;
    box.innerHTML = '<div class=before></div><div class=anchor></div><div class=after></div>';
    document.body.appendChild(box);
    boxes.push(box);
  }
  await frame();
  await frame();
  for (const box of boxes) {
    const mode = box.style.writingMode;
    if (mode === 'horizontal-tb') box.scrollTop = 334;
    else box.scrollLeft = mode.endsWith('rl') ? -334 : 334;
  }
  // One layout unit either side of the negative half-pixel tie.
  for (const size of [300, 300.484375, 300.5, 300.515625, 300, 380, 300]) {
    for (const box of boxes) box.firstElementChild.style.blockSize = size + 'px';
    await frame();
    await frame();
    for (const box of boxes) {
      const rect = box.getBoundingClientRect();
      const anchor = box.querySelector('.anchor').getBoundingClientRect();
      result.push([box.style.writingMode, size, box.scrollTop, box.scrollLeft,
                   anchor.top - rect.top, anchor.left - rect.left, anchor.right - rect.left]);
    }
  }
  fetch('/samples?' + encodeURIComponent(JSON.stringify(result)));
}
run();
</script>"""


def samples(browser, fixture, host=None):
    page = browser.new_page(viewport={"width": 800, "height": 600})
    try:
        if host:
            page.add_init_script(f"window.fixture = {json.dumps(fixture)};")
            page.route("**/main.js", lambda r: r.fulfill(content_type="text/javascript", body="""
                import {createBrowser} from './rechrom/rechrom.js';
                const transport = {async start({url}) {
                    if (url === 'https://timeline.test/')
                        return new Response(window.fixture, {headers:{'Content-Type':'text/html'}});
                    if (url.startsWith('https://timeline.test/samples?')) window.report = url;
                    return new Response(null, {status:204});
                }};
                window.instance = await createBrowser({
                    url:'https://timeline.test/', transport, canvas:document.querySelector('canvas')
                });
            """))
            page.goto(host)
            page.wait_for_function("!!window.report", timeout=60000)
            url = page.evaluate("window.report")
        else:
            page.route("**/*", lambda r: r.fulfill(content_type="text/html", body=fixture)
                       if r.request.url == ORIGIN else r.fulfill(status=204))
            with page.expect_request("**/samples?*") as request:
                page.goto(ORIGIN)
            url = request.value.url
        return json.loads(unquote(urlsplit(url).query))
    finally:
        page.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        host = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8080/"
        expected = samples(browser, PAGE)
        assert len(expected) == 8 and expected[2][3] != expected[3][3], expected
        actual = samples(browser, PAGE, host)
        assert actual == expected, (actual, expected)
        anchored = samples(browser, ANCHORED_PAGE)
        assert len(anchored) == 5 and anchored[2][0] > anchored[1][0], anchored
        actual = samples(browser, ANCHORED_PAGE, host)
        assert actual == anchored, (actual, anchored)
        positions = samples(browser, WRITING_MODES_PAGE)
        assert len(positions) == 35 and positions[10][2] == 335, positions
        actual = samples(browser, WRITING_MODES_PAGE, host)
        assert actual == positions, [(x, y) for x, y in zip(actual, positions) if x != y]
        count = len(expected) + len(anchored) + len(positions)
        print(f"All {count} scroll timeline and anchoring samples match Chromium {browser.version}")
        browser.close()
