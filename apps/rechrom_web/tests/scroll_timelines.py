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


VIEW_PAGE = """<!doctype html>
<style>
body { margin: 0 }
#port { height: 200px; width: 350px; overflow: auto; scroll-padding: 15px 25px;
        border: 4px solid; position: relative; scroll-timeline: --s }
#content { height: 1500px }
@keyframes move { from { margin-left: 0 } to { margin-left: 100px } }
.subject { height: 60px; width: 30px; position: absolute; top: 300px; view-timeline: --card }
.subject span, .item { display: block; animation: move linear both; animation-timeline: view();
                       width: 10px; height: 60px }
.subject span { animation-timeline: --card }
#s { animation-timeline: --s; animation-range: 0px 400px }
#inset { animation-timeline: view(10% 20%) }
#none { animation-timeline: view(0px) }
#tall { height: 300px }
</style>
<div id=port><div id=content></div>
  <div class=subject><span id=named></span><span id=s></span></div>
  <div class="subject item" id=cover></div>
  <div class="subject item" id=inset></div>
  <div class="subject item" id=none></div>
  <div class="subject item" id=entry style="animation-range: entry"></div>
  <div class="subject item" id=exit style="animation-range: exit"></div>
  <div class="subject item" id=contain style="animation-range: contain"></div>
  <div class="subject item" id=tall style="animation-range: entry-crossing"></div>
  <div class="subject item" id=subset style="animation-range: entry 50% exit 50%"></div>
</div>
<script>
async function run() {
  const port = document.querySelector('#port'), result = [];
  const frame = () => new Promise(r => requestAnimationFrame(r));
  await frame();
  for (const y of [0, 100, 120, 150, 175, 180, 240, 285, 310, 340, 360, 410, 0]) {
    port.scrollTop = y;
    await frame();
    await frame();
    for (const el of document.querySelectorAll('.item, span')) {
      result.push([el.id, y, Math.round(parseFloat(getComputedStyle(el).marginLeft) * 1000)]);
    }
  }
  fetch('/samples?' + encodeURIComponent(JSON.stringify(result)));
}
run();
</script>"""


SCOPE_PAGE = """<!doctype html>
<style>
body { margin: 0 }
@keyframes move { from { margin-left: 0 } to { margin-left: 100px } }
#outer { timeline-scope: --track, --photo }
#port { height: 200px; width: 350px; overflow: auto; border: 4px solid; position: relative;
        scroll-timeline: --track; scroll-padding: 15px 25px }
#content { height: 1200px; width: 750px }
#source { height: 60px; width: 30px; position: absolute; top: 300px; view-timeline: --photo }
.item { margin-left: 9px; animation: move linear both; animation-timeline: --track;
        width: 10px; height: 10px }
.photo { animation-timeline: --photo }
#other { height: 100px; overflow: auto }
</style>
<div id=outer>
  <div class=item id=scoped></div><div class="item photo" id=scopedView></div>
  <div id=port>
    <div id=content></div>
    <div class=item id=namedScroll style="position: absolute; top: 0"></div>
    <div id=source><div class="item photo" id=namedView></div></div>
  </div>
  <div id=other><div style="height:800px"></div></div>
</div>
<script>
async function run() {
  const frame = () => new Promise(r => requestAnimationFrame(r));
  const [outer, port, source, other] = ['outer', 'port', 'source', 'other'].map(
    id => document.getElementById(id));
  const result = [];
  await frame();
  await frame();
  for (const [label, change] of [
    ['start', () => { port.scrollTop = 200; port.scrollLeft = 300; other.scrollTop = 350; }],
    ['axis', () => port.style.scrollTimelineAxis = 'inline'],
    ['inset', () => source.style.viewTimelineInset = '10px 50px'],
    ['conflict', () => other.style.scrollTimelineName = '--track'],
    ['rename', () => port.style.scrollTimelineName = '--second'],
    ['hide', () => source.style.display = 'none'],
    ['show', () => source.style.display = 'block'],
    ['scope', () => port.style.timelineScope = '--photo'],
    ['back', () => port.style.timelineScope = 'none'],
    ['remove', () => other.remove()],
    ['restore', () => outer.appendChild(other)],
    ['scroll', () => other.scrollTop = 210],
  ]) {
    change();
    for (let n = 0; n < 4; n++) await frame();
    for (const el of document.querySelectorAll('.item')) {
      result.push([el.id, label, Math.round(parseFloat(getComputedStyle(el).marginLeft) * 1000)]);
    }
  }
  fetch('/samples?' + encodeURIComponent(JSON.stringify(result)));
}
run();
</script>"""


STICKY_VIEW_PAGE = """<!doctype html>
<style>
body { margin: 0 }
@keyframes move { from { padding-left: 0 } to { padding-left: 100px } }
#vertical, #horizontal { position: relative; overflow: auto; width: 300px; height: 200px;
    border: 5px solid; scroll-padding: 20px 40px 10px 30px }
#wrapper { position: absolute; top: 300px; height: 400px; width: 200px }
.sticky { position: sticky; top: 30px; width: 100px; height: 60px; view-timeline: --stuck }
.item { display: block; width: 1px; height: 1px; animation: move linear both;
        animation-timeline: --stuck }
#nested { position: absolute; left: 500px; width: 100px; height: 80px; top: 20px;
          view-timeline-name: --unused, --track, --track; view-timeline-axis: y, x;
          view-timeline-inset: 0px, auto; transform: translateX(120px) }
#x { animation-timeline: --track }
#xexit { animation-timeline: --track; animation-range: exit-crossing }
#xcontain { animation-timeline: --track; animation-range: contain }
</style>
<div id=vertical>
 <div style="height: 1600px"></div>
 <div id=wrapper><div class=sticky>
  <div class=item id=cover></div>
  <div class=item id=contain style="animation-range: contain"></div>
  <div class=item id=exit style="animation-range: exit"></div>
 </div></div>
</div>
<div id=horizontal>
 <div style="width: 1500px; height: 20px"></div>
 <div id=nested><div class=item id=x></div><div class=item id=xexit></div><div class=item id=xcontain></div></div>
</div>
<script>
async function run() {
  const frame = () => new Promise(r => requestAnimationFrame(r));
  const h = document.getElementById('horizontal'), v = document.getElementById('vertical');
  const result = [];
  await frame();
  await frame();
  for (const y of [0, 110, 140, 200, 260, 300, 350, 400, 500, 550, 600, 645, 720, 0]) {
    v.scrollTop = y;
    h.scrollLeft = y;
    await frame();
    await frame();
    for (const el of document.querySelectorAll('.item')) {
      result.push([el.id, y, Math.round(parseFloat(getComputedStyle(el).paddingLeft) * 1000)]);
    }
  }
  fetch('/samples?' + encodeURIComponent(JSON.stringify(result)));
}
run();
</script>"""


INDIVIDUAL_TRANSFORMS_PAGE = """<!doctype html>
<style>
body { margin: 0; height: 2000px }
@keyframes up { to { scale: 150% 3 2; translate: 30px 80% 5px; rotate: x 30deg } }
@keyframes down { from { scale: 2; translate: -60%; rotate: 0.25turn } to { scale: none; translate: none; rotate: none } }
@keyframes mixed { from { scale: .5; translate: 40px; rotate: 0deg } to { scale: 200% 3; translate: 5px 100px; rotate: 0.5turn } }
#port { height: 200px; width: 200px; overflow: auto; position: relative }
#space { height: 600px }
.item { width: 100px; height: 100px; position: absolute; top: 50px;
        animation: up linear both; animation-timeline: scroll(nearest) }
#down { animation-name: down }
#mixed { animation-name: mixed }
</style>
<div id=port><div id=space></div>
  <div class=item id=up></div><div class=item id=down></div><div class=item id=mixed></div>
</div>
<script>
async function run() {
  const result = [];
  const frame = () => new Promise(r => requestAnimationFrame(r));
  const port = document.getElementById('port');
  await frame();
  await frame();
  for (const y of [0, 100, 200, 300, 400, 0]) {
    port.scrollTop = y;
    await frame();
    await frame();
    for (const el of document.querySelectorAll('.item')) {
      const style = getComputedStyle(el);
      for (const property of ['translate', 'scale', 'rotate']) {
        result.push([el.id, property, y, style.getPropertyValue(property)]);
      }
    }
  }
  fetch('/samples?' + encodeURIComponent(JSON.stringify(result)));
}
run();
</script>"""


TRANSFORM_MATRIX_PAGE = """<!doctype html>
<style>
body { margin: 0 }
.item { width: 200px; height: 100px; border: 5px solid; padding: 5px; transform-origin: 80% 60% }
#simple { transform: translate(20%, -50%) }
#mixed { transform: translate(50%, 20px) scale(1.25); translate: 30px; rotate: 35deg; scale: 4 }
#origin { transform: rotate(90deg) }
#zoom { zoom: 2; transform: translate(25%, -40px) }
#hidden { display:none; transform: translateX(30px) }
#matrix { transform: matrix(1, 0.5, -0.5, 1, 3, 8) }
#volume { transform: translate3d(30px, 15px, -20px) scale3d(3, 4, 5) }
#independent { translate: 30px; rotate: 90deg }
rect { transform: translate(50%, 50%) }
#fill { transform-box: fill-box }
#stroke { transform-box: stroke-box; stroke-width: 10; stroke: blue }
</style>
<div class=item id=simple></div><div class=item id=mixed></div><div class=item id=origin></div>
<div class=item id=zoom></div><div class=item id=hidden></div><div class=item id=matrix></div>
<div class=item id=volume></div><div class=item id=independent></div>
<svg width="300" height="150" viewBox="0 0 120 90">
 <rect id="fill" width="40" height="20"></rect><rect id="stroke" width="40" height="20"></rect>
 <rect id="view" width="40" height="20"></rect>
</svg>
<script>
const result = [];
async function run() {
  const frame = () => new Promise(r => requestAnimationFrame(r));
  for (const width of [200, 320]) {
    for (const el of document.querySelectorAll('.item')) el.style.width = width + 'px';
    for (const el of document.querySelectorAll('rect')) el.setAttribute('width',width / 5);
    await frame();
    await frame();
    for (const el of document.querySelectorAll('.item,rect')) {
      result.push([el.id, width, getComputedStyle(el).transform]);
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
        for fixture, size in [
            (VIEW_PAGE, 130),
            (SCOPE_PAGE, 48),
            (STICKY_VIEW_PAGE, 84),
            (INDIVIDUAL_TRANSFORMS_PAGE, 54),
            (TRANSFORM_MATRIX_PAGE, 22),
        ]:
            expected = samples(browser, fixture)
            assert len(expected) == size and len({x[-1] for x in expected}) > 3, expected
            actual = samples(browser, fixture, host)
            assert len(actual) == size, len(actual)
            assert actual == expected, [(x, y) for x, y in zip(actual, expected) if x != y]
            count += size
        print(f"All {count} scroll timeline and anchoring samples match Chromium {browser.version}")
        browser.close()
