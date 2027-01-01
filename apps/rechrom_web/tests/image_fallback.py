"""Compare failed image layout, alt text updates and recovery to Chromium."""

import json
import os
import sys
from urllib.parse import unquote, urlsplit

from playwright.sync_api import sync_playwright


PAGE = """<!doctype html><meta charset="utf-8">
<style>
body { margin: 8px; font: 16px/20px Arial }
img { vertical-align: middle; background-color: #dfecff }
</style>
<div>0. <img src="/missing.png" alt="Logo"> After</div>
<div>1. <img src="/missing.png" title="Provided title"> After</div>
<div>2. <img src="/missing.png" alt="Backup"> After</div>
<div>3. <img alt="No src"> After</div>
<div>4. <img src="/missing.png"> After</div>
<div>5. <img src="/missing.png" alt=""> After</div>
<div>6. <img src="/invalid.png" width="120" height="24" alt="Invalid image"> After</div>
<div>7. <img src="/offline.png" alt="Offline"> After</div>
<script>
const images = Array.from(document.images);
const [logo, title, recovered, absent] = images;
const phases = [];
function record() {
  phases.push(images.map(i => [i.offsetWidth, i.offsetHeight, i.naturalWidth, i.complete]));
}
function afterLayout(f) {
  requestAnimationFrame(() => requestAnimationFrame(f));
}
window.addEventListener('load', () => afterLayout(() => {
  record();
  logo.alt = 'New longer description';
  title.setAttribute('title', 'Title');
  absent.alt = 'More text for source';
  recovered.onload = () => afterLayout(() => {
    record();
    logo.removeAttribute('alt');
    title.alt = '';
    recovered.onerror = () => afterLayout(() => {
      record();
      fetch('/dimensions?' + encodeURIComponent(JSON.stringify(phases)));
    });
    recovered.src = '/invalid.png';
  });
  recovered.src = '/valid.svg';
}));
</script>"""


def sample(browser, host, native, observed):
    page = browser.new_page(viewport={"width": 800, "height": 514 if native else 600})
    requests = []

    def missing(route):
        requests.append(route.request.url)
        route.fulfill(content_type="text/plain", status=404, body="Not found")

    html = PAGE.replace("</style>", "img[alt] { color: blue }</style>") if observed else PAGE
    page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=html))
    page.route("**/missing.png", missing)
    page.route("**/offline.png", lambda r: r.abort())
    page.route("**/invalid.png", lambda r: r.fulfill(content_type="image/png", body="bad image"))
    page.route("**/valid.svg", lambda r: r.fulfill(
        content_type="image/svg+xml",
        body='<svg xmlns="http://www.w3.org/2000/svg" width="25" height="40"/>',
    ))
    page.route("**/dimensions?*", lambda r: r.fulfill(status=204))
    try:
        with page.expect_request("**/dimensions?*", timeout=60000) as report:
            page.goto(host + ("welcome.html" if native else ""), wait_until="commit")
        return len(requests), json.loads(unquote(urlsplit(report.value.url).query))
    finally:
        page.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        host = sys.argv[1].rstrip("/") + "/"
        for observed in (False, True):
            expected = sample(browser, host, True, observed)
            actual = sample(browser, host, False, observed)
            # Without CSS invalidation, clearing the text leaves the existing
            # icon intact. An attribute selector causes the host to restyle.
            assert expected[1][-1][1][:2] == ([0, 0] if observed else [16, 16])
            assert actual == expected, (actual, expected)
        print("Broken images, alternative text and source replacement match Chromium", browser.version)
        browser.close()
