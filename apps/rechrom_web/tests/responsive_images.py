"""Compare lazy sizes=auto requests and decoded widths against Chromium."""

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


def sample(browser, host, native):
    page = browser.new_page(viewport={"width": 800, "height": 514 if native else 600})
    requests = []

    def image(route):
        name = urlsplit(route.request.url).path.rsplit("/", 1)[-1]
        width = {"small.svg": 50, "medium.svg": 100, "large.svg": 150}[name]
        requests.append(name)
        route.fulfill(content_type="image/svg+xml", body=(
            f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{width}"/>'
        ))

    page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=PAGE))
    page.route("**/*.svg", image)
    page.route("**/samples?*", lambda r: r.fulfill(status=204))
    try:
        with page.expect_request("**/samples?*", timeout=60000) as report:
            page.goto(host + ("welcome.html" if native else ""), wait_until="commit")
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
        browser.close()
