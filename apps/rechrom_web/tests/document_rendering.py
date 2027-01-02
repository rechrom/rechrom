"""Compare HTML presentation and image loading in Chromium and the local Web build."""
import base64
from contextlib import ExitStack
import json
import os
import sys
from urllib.parse import unquote, urlsplit

from playwright.sync_api import sync_playwright


ORIGIN = "https://render.test"
PAGE = """<!doctype html><meta charset=utf-8>
<style>
body { margin:0 }
#tile { background:url(http://render.test//icons/tile.png); height:40px }
#menu { display:none }
#clip { position:absolute; top:80px; left:660px; width:60px; height:40px; overflow:clip }
#clip img { position:absolute; top:40px }
#sample { font:20px ui-sans-serif, system-ui, sans-serif }
#lines { font:16px Helvetica, sans-serif }
#poster { position:absolute; left:500px; top:100px }
#spectrum { position:absolute; left:500px; top:200px; width:120px; height:50px;
  background:-webkit-linear-gradient(0deg, red 30%, blue 70%) }
#initial { font:16px/20px monospace }
#initial::first-letter { font-size:32px; line-height:40px }
#generated { --size:17px }
#generated::before { content:""; display:block; height:9px }
#generated::after { --size:var(--missing, inherit); content:""; display:block;
  height:var(--size, 3px) }
</style>
<div id=tile></div>
<div id=clip><img loading=lazy width=32 height=32 src="/edge.png"></div>
<div id=menu><img loading=lazy width=32 height=32 src="/badge.png"></div>
<img loading=lazy width=32 height=32 src="/visible.png">
<p><center>Release<p><font size="+2" id=large>Version</font>
<p><font size="-1px" id=small>Date</font></center>
<span id=sample>Wiim 123</span>
<div id=lines>News<br>Second line<br>Third line</div>
<video id=poster width=90 height=66 preload=none poster="/poster.png">
  <track id=captions kind=captions label=English srclang=en>
</video>
<div id=spectrum></div>
<div id=generated></div>
<div id=initial><span id=word>A</span></div>
<table><tr><td id=cell background="  cells/paper.png  ">Cell</td></tr></table>
<script>
function report(event) {
  const byId = id => document.getElementById(id);
  const sample = byId('sample');
  const width = sample.getBoundingClientRect().width;
  sample.style.fontFamily = 'system-ui, sans-serif';
  const video = byId('poster');
  const element = byId('captions');
  const list = video.textTracks;
  const track = element.track;
  const tracks = [list.length, list[0] === track, list.getTrackById('captions') === track,
                  track.kind, track.label, track.language, track.mode, track.cues === null];
  track.mode = 'hidden';
  tracks.push(track.mode, track.cues.length, track.cues === track.cues);
  element.remove();
  tracks.push(list.length, list[0] === undefined, list.getTrackById('captions') === null);
  video.appendChild(element);
  tracks.push(list[0] === track);
  // A valid but unsupported language falls back during date formatting.
  // An invalid identifier must still fail at canonicalization.
  let invalidTag;
  try { Intl.getCanonicalLocales('en_US'); } catch (e) { invalidTag = e.name; }
  const descriptor = name => Object.getOwnPropertyDescriptor(Document.prototype, name);
  const accessors = ['cookie', 'domain', 'URL', 'documentURI'].map(name => {
    const d = descriptor(name);
    return d && [typeof d.get, typeof d.set, d.configurable, d.enumerable];
  });
  const parsed = new DOMParser().parseFromString('<body></body>', 'text/html');
  const created = document.implementation.createHTMLDocument('detached');
  let domainError;
  try { created.domain = location.hostname; } catch (e) { domainError = e.name; }
  // A setlike uses the face itself as the key, including in forEach.
  const face = new FontFace('IteratorTest', 'local(IteratorTest)');
  const fonts = document.fonts;
  fonts.add(face);
  const keys = Array.from(fonts.keys());
  const entries = Array.from(fonts.entries());
  const fontIteration = [keys.includes(face), entries.some(([k, v]) => k === face && v === face)];
  fonts.forEach((v, k, owner) => {
    if (v === face) fontIteration.push(k === face, owner === fonts);
  });
  fonts.delete(face);
  // The same Text node owns the remainder, including an empty remainder.
  // A Range selecting the whole node also includes the first-letter fragment.
  const word = byId('word');
  const firstLetter = ['A', 'ABC'].map(value => {
    word.firstChild.data = value;
    const range = document.createRange();
    range.selectNodeContents(word.firstChild);
    return [word.offsetWidth, word.innerText,
            Array.from(range.getClientRects(), r => Math.round(r.width))];
  });
  // A new leading sibling takes over ::first-letter. Blink restores the
  // original node's full fragment, including its range geometry.
  const leading = document.createElement('span');
  leading.textContent = 'Z';
  word.parentNode.insertBefore(leading, word);
  function measureRestored() {
    const restored = document.createRange();
    restored.selectNodeContents(word.firstChild);
    firstLetter.push([word.offsetWidth, word.innerText,
                      Array.from(restored.getClientRects(), r => Math.round(r.width))]);
  }
  measureRestored();
  word.firstChild.data = 'Changed';
  measureRestored();
  leading.remove();
  // Pseudo-elements have a parent but are visited outside its child list.
  const generated = byId('generated');
  const heights = [generated.offsetHeight];
  const child = document.createElement('div');
  child.style.height = '13px';
  generated.appendChild(child);
  heights.push(generated.offsetHeight);
  child.remove();
  heights.push(generated.offsetHeight);
  // Canvas bitmap dimensions supply the natural size without getContext().
  // The integer attribute pair contributes aspect-ratio, not CSS width or height.
  const canvas = document.createElement('canvas');
  canvas.style.cssText = 'position:absolute;left:0;top:0;visibility:hidden';
  document.body.appendChild(canvas);
  const canvasSize = () => [canvas.offsetWidth, canvas.offsetHeight,
                            getComputedStyle(canvas).aspectRatio];
  canvas.width = 480;
  const canvasSizes = [canvasSize()];
  canvas.height = 320;
  canvas.style.width = '240px';
  canvasSizes.push(canvasSize());
  canvas.height = 240;
  canvasSizes.push(canvasSize());
  canvas.remove();
  // The HTML background is a presentation hint. Removing an overriding
  // declaration reveals the original URL until the attribute is removed.
  const cell = byId('cell');
  const background = () => getComputedStyle(cell).backgroundImage;
  const backgrounds = [background()];
  cell.style.backgroundImage = 'none';
  backgrounds.push(background());
  cell.style.removeProperty('background-image');
  backgrounds.push(background());
  cell.removeAttribute('background');
  backgrounds.push(background());
  // A system strike may use fallback faces internally. Only normal line
  // height includes their metrics, and only on lines using those glyphs.
  const lines = document.createElement('div');
  lines.style.cssText = 'position:absolute;left:0;top:0;font:14px Arial';
  lines.innerHTML = '<div>A</div><div>A松</div><div>A</div>';
  document.body.appendChild(lines);
  const measureLines = () => Array.from(lines.children, line => line.offsetHeight);
  const lineHeights = [measureLines()];
  lines.style.lineHeight = '18px';
  lineHeights.push(measureLines());
  // The two adjacent pairs reduce different sides of their glyphs.
  // Changing text-spacing-trim must also invalidate the shaped range.
  lines.lang = 'zh';
  lines.style.font = '13px sans-serif';
  lines.innerHTML = '<span>》、《</span>';
  const punctuation = lines.firstElementChild;
  const punctuationWidths = ['normal', 'space-all', 'normal'].map(value => {
    punctuation.style.setProperty('text-spacing-trim', value);
    return punctuation.getBoundingClientRect().width;
  });
  // The phrase-tailored iterator shares the normal break scan, including
  // when this host has no phrase service for the requested language.
  lines.style.cssText = 'position:absolute;width:5ch;font:16px/20px monospace;word-break:auto-phrase';
  lines.lang = 'en';
  lines.textContent = 'alpha beta gamma';
  const phrase = [getComputedStyle(lines).wordBreak, lines.offsetHeight];
  lines.lang = 'zh-Hant';
  lines.style.width = '33px';
  lines.textContent = '香港科技大學';
  phrase.push(lines.offsetHeight);
  lines.remove();
  // SVGPathElement normalizes arcs and quadratics for length queries. A
  // detached path also clamps distances and reflects mutations of d.
  const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  const pathMetrics = ['M10 0A10 10 0 0 1 0 10', 'M0 0Q20 40 24 2T62 8'].map(d => {
    path.setAttribute('d', d);
    const length = path.getTotalLength();
    const round = v => Math.round(v * 100);
    return [round(length), ...[-1, length / 2, length + 1].map(distance => {
      const point = path.getPointAtLength(distance);
      return [round(point.x), round(point.y)];
    })];
  });
  const result = [
    byId('large').parentElement.parentElement.tagName,
    getComputedStyle(byId('large')).fontSize,
    getComputedStyle(byId('small')).fontSize,
    width === sample.getBoundingClientRect().width,
    byId('lines').getBoundingClientRect().height,
    byId('poster').offsetWidth, byId('poster').offsetHeight,
    getComputedStyle(byId('poster')).aspectRatio,
    getComputedStyle(byId('spectrum')).backgroundImage, tracks,
    heights,
    new Date(2026, 2, 5).toLocaleString('default', {month: 'long'}),
    Intl.getCanonicalLocales(['ABCDE-us', 'iw-IL']), invalidTag,
    accessors, document.URL, parsed.documentURI, created.URL, domainError,
    event.type, event.target.isConnected, event.target.naturalWidth, fontIteration, firstLetter,
    canvasSizes, backgrounds, lineHeights, punctuationWidths, phrase, pathMetrics
  ];
  fetch('/result?' + encodeURIComponent(JSON.stringify(result)));
}
document.addEventListener('click', () => {
  document.getElementById('menu').style.display = 'block';
  document.getElementById('clip').style.overflow = 'visible';
});
window.addEventListener('load', () => {
  // The loader keeps a detached image with a pending event alive even
  // after the last script reference disappears.
  const image = document.createElement('img');
  image.onload = image.onerror = report;
  image.src = '/preload.png';
});
</script>"""
# Two frames have identical content, but only one may see the root bounds.
FRAMES = """<!doctype html>
<style>
#clip { display:flex; height:24px; overflow:clip; margin-top:80px }
iframe { width:120px; height:100px; border:4px solid }
</style>
<div id=clip><iframe src="/child"></iframe><iframe src="https://other.test/child"></iframe></div>
<script>
document.addEventListener('click', () => document.getElementById('clip').style.height = '120px');
</script>"""
# One external SVG at different container sizes in each child Document.
# The SVG image element resolves 100% against its 28px viewport. The
# 2:1 viewBox leaves one row of whitespace at each edge, exactly once.
MARK = """<svg xmlns="http://www.w3.org/2000/svg" width="80" height="40" viewBox="0 0 80 40">
<rect width="80" height="40" fill="#157846"/></svg>"""
CHILD = """<!doctype html>
<body style="margin:0">
<div id=target style="height:40px"></div>
<img loading=lazy width=32 height=32 src="/child.png">
<img style="position:absolute;left:40px;top:44px;height:20px" src="/mark.svg">
<div style="position:absolute;left:40px;top:72px;width:64px;height:20px;
            background:url(/mark.svg) no-repeat 0 0 / 32px 16px"></div>
<svg style="position:absolute;left:76px;top:72px" width="28" height="16">
  <image href="/mark.svg" width="100%" height="100%"/>
</svg>
<script>
new IntersectionObserver(([entry]) => {
  const root = entry.rootBounds;
  fetch('/intersection/' + [entry.intersectionRect.height, entry.intersectionRatio,
                            root && root.width].join('/'));
}, {threshold:[0, 1]}).observe(document.getElementById('target'));
</script>"""
# Border and mask images must use the current style even when the same
# physical fragments survive every frame. A color-only final background
# layer keeps the preceding tiles. Exercise both sides of the sweep seam
# while shifting the mask independently of its clip. The last tile is
# wider than its box, so min(25%, 75%) must resolve against -40px.
REPAINT = """<!doctype html>
<style>
body { margin:0 }
div { position:absolute; top:24px; box-sizing:border-box; width:160px; height:100px }
#box { left:24px; border:12px solid red }
#mask { left:208px; background:blue }
#stripes { left:24px; top:136px;
  background:linear-gradient(red 50%, transparent 50%) 0 -4px / 100% calc(12px * sqrt(4)) repeat-y, blue }
#cutouts { left:208px; top:136px; background:blue;
  mask:conic-gradient(at calc(100% / 2) 50%, black 25%, transparent 0 50%, black 0 75%, transparent 0)
       0 0 / 32px 100% repeat-x }
#wide { left:24px; top:248px;
  background:linear-gradient(90deg, red 50%, blue 50%) 0 0 / 200px 100% no-repeat }
.b #stripes { background-position:0 calc(16px / 4) }
.b #cutouts { mask-position:calc(8px * tan(45deg)) 0 }
.b #wide { background-position:min(25%, 75%) 0 }
/* The transparent half must leave the backdrop itself unchanged, even
   when the masked pseudo-element has no foreground of its own. */
#backdrop { left:208px; top:248px; background:red }
#backdrop::after { content:""; position:absolute; inset:0; backdrop-filter:invert(1);
  mask:linear-gradient(90deg, transparent 50%, black 50%) }
#scroll { left:400px; overflow-y:scroll }
#scroll::-webkit-scrollbar { width:20px }
#scroll::-webkit-scrollbar-thumb { background:blue }
#scroll::-webkit-scrollbar-thumb:hover { background:red }
#scroll::-webkit-scrollbar-thumb:active { background:lime }
.a #box { border-image:linear-gradient(red, red) 8; background:red }
.b #box { border-image:linear-gradient(lime, lime) 8; background:blue }
.a #mask { -webkit-mask-box-image:linear-gradient(90deg, black 50%, transparent 50%) 0 fill }
.b #mask { -webkit-mask-box-image:linear-gradient(90deg, transparent 50%, black 50%) 0 fill }
</style>
<body class=a><div id=box></div><div id=mask></div>
<div id=stripes></div><div id=cutouts></div><div id=wide></div><div id=backdrop></div>
<div id=scroll><section style="height:300px"></section></div>
<script>
let frame = 0;
function repaint() {
  document.body.className = ++frame % 2 ? 'a' : 'b';
  if (frame < 20) requestAnimationFrame(repaint);
  else requestAnimationFrame(() => fetch('/repainted'));
}
requestAnimationFrame(repaint);
</script>"""
BLUE = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFklEQVR4nGPkijrBwMDAxMDAwMDAAAANfAEwmu8nswAAAABJRU5ErkJggg=="


def check(browser, host):
    page = browser.new_page(viewport={"width": 800, "height": 600})
    requests = []

    def serve(route):
        url = route.request.url
        requests.append(url)
        if url == ORIGIN + "/":
            route.fulfill(content_type="text/html", body=PAGE)
        elif url == ORIGIN + "/repaint":
            route.fulfill(content_type="text/html", body=REPAINT)
        elif url == ORIGIN + "/frames":
            route.fulfill(content_type="text/html", body=FRAMES)
        elif url.endswith("/child"):
            route.fulfill(content_type="text/html", body=CHILD)
        elif url.endswith("/mark.svg"):
            route.fulfill(content_type="image/svg+xml", body=MARK)
        elif url.endswith(".png"):
            route.fulfill(content_type="image/png", body=base64.b64decode(BLUE))
        else:
            route.fulfill(status=204)

    try:
        if host:
            # Reply through the public transport so the guest has the same
            # HTTPS URL as the reference without contacting an external site.
            page.route("**/main.js", lambda r: r.fulfill(content_type="text/javascript", body="""
                import {createBrowser} from './rechrom/rechrom.js';
                window.requests = [];
                const transport = {async start({url}) {
                    requests.push(url);
                    if (url === 'https://render.test/')
                        return new Response(window.html, {headers:{'Content-Type':'text/html'}});
                    if (url === 'https://render.test/repaint')
                        return new Response(window.repaint, {headers:{'Content-Type':'text/html'}});
                    if (url.endsWith('/frames') || url.endsWith('/child'))
                        return new Response(url.endsWith('/frames') ? window.framesPage : window.childPage,
                                            {headers:{'Content-Type':'text/html'}});
                    if (url.endsWith('/mark.svg'))
                        return new Response(window.mark, {headers:{'Content-Type':'image/svg+xml'}});
                    if (url.endsWith('/poster.png'))
                        await new Promise(resolve => window.deliverPoster = resolve);
                    if (url.endsWith('.png'))
                        return new Response(window.png, {headers:{'Content-Type':'image/png'}});
                    return new Response(null, {status:204});
                }};
                window.instance = await createBrowser({
                    url:'https://render.test/', transport,
                    canvas:document.querySelector('canvas'),
                    onFirstFrame() { document.querySelector('output').hidden = true; }
                });
            """))
            page.add_init_script(f"""
                window.html = {json.dumps(PAGE)};
                window.framesPage = {json.dumps(FRAMES)};
                window.childPage = {json.dumps(CHILD)};
                window.mark = {json.dumps(MARK)};
                window.repaint = {json.dumps(REPAINT)};
                window.png = Uint8Array.from(atob({json.dumps(BLUE)}), c => c.charCodeAt(0));
            """)
            page.goto(host)
            # Finish the poster after layout and check paint on the resident video.
            page.wait_for_function("""() => !!window.deliverPoster
                && document.querySelector('output').hidden
                && document.querySelector('canvas').getContext('2d')
                    .getImageData(100, 105, 1, 1).data.slice(0, 3).join() === '10,90,200'""",
                timeout=60000)
            page.evaluate("deliverPoster()")
            page.wait_for_function("""() => window.requests?.some(u => u.includes('/result?'))
                && requests.some(u => u.endsWith('/visible.png'))
                && document.querySelector('output').hidden""", timeout=60000)
            requests = page.evaluate("requests")
        else:
            page.route("**/*", serve)
            with page.expect_response("**/visible.png"), page.expect_response("**/result?*"):
                page.goto(ORIGIN + "/")
        result = next(u for u in requests if "/result?" in u)
        metrics = json.loads(unquote(urlsplit(result).query))
        assert ORIGIN + "//icons/tile.png" in requests, requests
        assert ORIGIN + "/cells/paper.png" in requests, requests
        assert ORIGIN + "/preload.png" in requests, requests
        assert ORIGIN + "/badge.png" not in requests, requests
        # The lazy observer expands scrollports, but overflow:clip still
        # clips the target. A nonempty image touching the edge has zero area.
        assert ORIGIN + "/edge.png" not in requests, requests
        if host:
            page.wait_for_function("""() => document.querySelector('canvas').getContext('2d')
                .getImageData(545, 219, 1, 1).data.slice(0, 3).join() === '10,90,200'""")
            # Prefixed angles start on the positive x axis.
            assert page.evaluate("""() => {
                const ctx = document.querySelector('canvas').getContext('2d');
                const pixel = x => ctx.getImageData(x, 311, 1, 1).data.slice(0, 3).join();
                return pixel(515) === '255,0,0' && pixel(605) === '0,0,255';
            }""")
            assert not page.evaluate("requests.includes('https://render.test/badge.png')")
            assert not page.evaluate("requests.includes('https://render.test/edge.png')")
            page.mouse.click(100, 105)
            page.wait_for_function("requests.includes('https://render.test/edge.png')")
            page.wait_for_function("requests.includes('https://render.test/badge.png')")
        else:
            with page.expect_request("**/badge.png"), page.expect_request("**/edge.png"):
                page.mouse.click(100, 30)
        if host:
            page.evaluate("instance.navigate('https://render.test/repaint')")
            page.wait_for_function("requests.includes('https://render.test/repainted')")
            # The new fill confirms the guest has presented the final frame.
            page.wait_for_function("""() => document.querySelector('canvas').getContext('2d')
                .getImageData(50, 136, 1, 1).data.slice(0, 3).join() === '0,0,255'""")
            # After the last animation frame, releasing a stationary thumb
            # must repaint :active back to :hover without another mouse move.
            def thumb(rgb):
                page.wait_for_function("""rgb => document.querySelector('canvas').getContext('2d')
                    .getImageData(550, 120, 1, 1).data.slice(0, 3).join() === rgb""",
                    arg=rgb, timeout=5000)

            thumb("0,0,255")
            page.mouse.move(550, 120)
            thumb("255,0,0")
            page.mouse.down()
            thumb("0,255,0")
            page.mouse.up()
            thumb("255,0,0")
        else:
            with page.expect_request("**/repainted"):
                page.goto(ORIGIN + "/repaint")
        # Chromium captures both surfaces at device scale 1. Skip the Web
        # build's 86px toolbar to compare the complete painted boxes.
        clip = dict(x=24, y=24 + (86 if host else 0), width=344, height=324)
        boxes = page.screenshot(clip=clip)
        # The parent initially exposes exactly half of each target and no
        # image pixels. Removing that clip must resume both image requests.
        other = "https://other.test"
        half = [ORIGIN + "/intersection/20/0.5/800", other + "/intersection/20/0.5/"]
        full = [ORIGIN + "/intersection/40/1/800", other + "/intersection/40/1/"]
        images = [origin + "/child.png" for origin in (ORIGIN, other)]
        if host:
            page.evaluate("instance.navigate('https://render.test/frames')")
            ready = "urls => urls.every(url => requests.includes(url))"
            page.wait_for_function(ready, arg=half)
            assert not page.evaluate("urls => urls.some(url => requests.includes(url))", images)
            page.mouse.click(100, 105)
            page.wait_for_function(ready, arg=full + images)
            # A correct natural size alone does not prove the child painted.
            page.wait_for_function("""() => {
                const ctx = document.querySelector('canvas').getContext('2d');
                const green = (x, y) => ctx.getImageData(x, y, 1, 1).data.slice(0, 3).join() === '21,120,70';
                return [52, 180].every(x => green(x + 39, 214) && green(x + 31, 242));
            }""")
        else:
            with ExitStack() as stack:
                for url in half:
                    stack.enter_context(page.expect_request(url))
                page.goto(ORIGIN + "/frames")
            assert not set(images).intersection(requests)
            with ExitStack() as stack:
                for url in full + images:
                    stack.enter_context(page.expect_request(url))
                page.mouse.click(100, 30)
        marks = [page.screenshot(clip=dict(x=x, y=128 + (86 if host else 0), width=64, height=48))
                 for x in (52, 180)]
        return metrics, boxes, marks
    finally:
        page.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        reference, expected_boxes, expected_marks = check(browser, None)
        host = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8080/"
        actual, boxes, marks = check(browser, host)
        assert actual == reference, (actual, reference)
        assert boxes == expected_boxes, "Retained border, gradient or mask differs from Chromium"
        assert marks == expected_marks, "Frame SVG images or backgrounds differ from Chromium"
        print("Image requests and presentation match Chromium", actual)
        browser.close()
