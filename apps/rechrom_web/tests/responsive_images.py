"""Compare responsive image selection and density-corrected dimensions with Chromium."""

import json
import os
import sys
from urllib.parse import unquote, urlsplit

from playwright.sync_api import sync_playwright


PAGE = """<!doctype html><style>
body { margin: 0 }
div { width: 48px }
img { display: block; width: 100%; height: 48px; object-fit: cover }
</style>
<div>
  <img loading="lazy" width="150" height="150" sizes="auto, 150px"
       src="large.svg" srcset="small.svg 50w, large.svg 150w">
  <img loading="lazy" sizes="auto" srcset="small.svg 50w, large.svg 150w">
  <img loading="lazy" style="width:80px" sizes="auto, 150px"
       srcset="medium.svg 100w, large.svg 150w">
</div>
<script>
const images = Array.from(document.images);
const loaded = images.map(() => 0);
images.forEach((image,i) => image.addEventListener('load', () => {
  ++loaded[i];
  if (loaded.every(Boolean)) {
    const result = images.map(img => [img.currentSrc.split('/').pop(), img.naturalWidth]);
    fetch('/samples?' + encodeURIComponent(JSON.stringify(result)));
  }
}));
</script>"""


DENSITY = """<!doctype html><style>img { display:block }</style>
<img src="shared.svg">
<img srcset="shared.svg 2x">
<img id="resized" srcset="shared.svg 101w" sizes="101px">
<img srcset="header.svg 1.5x">
<img srcset="width-only.svg 2x">
<img srcset="absolute.svg 2x">
<img src="zero.svg">
<div style="position:fixed;left:0;top:0;width:90px;height:60px;
            background:url(zero.svg) 0 0 / 45px 35px no-repeat"></div>
<div style="position:fixed;left:100px;top:0;width:64px;height:48px;
            background:url(fixed.svg) 0 0 / 64px 48px no-repeat"></div>
<picture><source id="first" srcset="shared.svg" width="84" height="29">
<img src="shared.svg" width="25" height="25"></picture>
<picture><source id="second" srcset="shared.svg" width="88" height="31">
<source srcset="shared.svg" width="31" height="33">
<img src="shared.svg" width="25" height="25"></picture>
<picture><source id="conditional" media="(width < 1px)" srcset="shared.svg" width="61" height="27">
<source media="screen" srcset="shared.svg" width="47" height="23">
<img src="shared.svg" width="25" height="25"></picture>
<script>
const resized = document.getElementById('resized');
const measure = () => Array.from(document.images, img => {
  const box = img.getBoundingClientRect();
  return [img.naturalWidth, img.naturalHeight, box.width, box.height];
});
window.onload = () => {
  const samples = [measure()];
  const first = document.getElementById('first');
  first.setAttribute('width', '64');
  const conditional = document.getElementById('conditional');
  conditional.setAttribute('media', '(width > 1px)');
  resized.sizes = '50.5px';
  requestAnimationFrame(() => requestAnimationFrame(() => {
    samples.push(measure());
    first.removeAttribute('height');
    conditional.setAttribute('media', 'print');
    document.getElementById('second').remove();
    resized.sizes = '101px';
    requestAnimationFrame(() => requestAnimationFrame(() => {
      samples.push(measure());
      fetch('/samples?' + encodeURIComponent(JSON.stringify(samples)));
    }));
  }));
};
</script>"""


def sample(browser, host, native, html=PAGE):
    page = browser.new_page(viewport={"width": 800, "height": 514 if native else 600})
    requests = []

    def image(route):
        name = urlsplit(route.request.url).path.rsplit("/", 1)[-1]
        if html == DENSITY:
            size = {
                "width-only.svg": 'width="90"',
                "absolute.svg": 'width="5in" height="5in" viewBox="0 0 360 360"',
                "zero.svg": 'width="0" height="25"',
                "fixed.svg": 'width="80" height="40" preserveAspectRatio="xMidYMid meet"',
            }.get(name, 'width="101" height="41"')
        else:
            width = {"small.svg": 50, "medium.svg": 100, "large.svg": 150}[name]
            size = f'width="{width}" height="{width}"'
        requests.append(name)
        fill = '<rect width="100%" height="100%" fill="#3080ce"/>' if name == "zero.svg" else ""
        if name == "fixed.svg":
            fill = '<rect width="80" height="40" fill="#3080ce"/>'
        route.fulfill(content_type="image/svg+xml",
                      headers={"Content-DPR": "2"} if name == "header.svg" else {},
                      body=f'<svg xmlns="http://www.w3.org/2000/svg" {size}>{fill}</svg>')

    page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=html))
    page.route("**/*.svg", image)
    page.route("**/samples?*", lambda r: r.fulfill(status=204))
    try:
        with page.expect_request("**/samples?*", timeout=60000) as report:
            page.goto(host + ("welcome.html" if native else ""), wait_until="commit")
        if html == DENSITY and not native:
            # The SVG has zero natural width. Its explicit CSS background
            # container must still paint the entire 45 x 35 rectangle.
            # Without a viewBox, the fixed-size image also fills its whole
            # container even when its authored alignment requests meet.
            page.wait_for_function("""() => {
              const ctx = document.querySelector('canvas').getContext('2d');
              const {data} = ctx.getImageData(0, 0, ctx.canvas.width, ctx.canvas.height);
              let count = 0;
              for (let i = 0; i < data.length; i += 4) {
                if (data[i] === 48 && data[i+1] === 128 && data[i+2] === 206) count++;
              }
              return count === 45 * 35 + 64 * 48;
            }""", timeout=15000)
        return sorted(requests), json.loads(unquote(urlsplit(report.value.url).query))
    finally:
        page.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        host = sys.argv[1].rstrip("/") + "/"
        expected = sample(browser, host, True)
        assert expected == (["medium.svg", "small.svg"], [
            ["small.svg", 48], ["small.svg", 48], ["medium.svg", 80]
        ]), expected
        actual = sample(browser, host, False)
        assert actual == expected, (actual, expected)
        print("Lazy image requests and natural widths match Chromium", browser.version)
        # The pictures share one URL. The last switches between sources
        # on media mutation, replacing its retained query each time.
        expected = sample(browser, host, True, DENSITY)
        assert [row[-1][2:] for row in expected[1]] == [[47, 23], [61, 27], [47, 23]], expected
        actual = sample(browser, host, False, DENSITY)
        assert actual == expected, (actual, expected)
        print("Shared images, picture dimensions, sizes mutations and Content-DPR match Chromium", browser.version)
        browser.close()
