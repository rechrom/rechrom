"""Compare default frame dimensions and CSS overrides with host Chromium."""

import json
import os
import sys
from urllib.parse import unquote, urlsplit

from playwright.sync_api import sync_playwright


PAGE = """<!doctype html><style>
body { margin:0; width:480px }
iframe { border:0; display:block }
</style>
<iframe style="display:inline;border:2px solid"></iframe>
<iframe style="width:100%"></iframe>
<iframe height="70"></iframe>
<iframe style="height:0;width:0"></iframe>
<iframe style="width:180px;aspect-ratio:2"></iframe>
<iframe style="max-width:200px;max-height:75px"></iframe>
<iframe style="writing-mode:vertical-rl"></iframe>
<iframe style="zoom:1.5"></iframe>
<script>
const frames = Array.from(document.querySelectorAll('iframe'));
function size(frame) {
  const r = frame.getBoundingClientRect();
  return [r.width, r.height];
}
const results = frames.map(size);
frames[1].style.height = '0px';
results.push(size(frames[1]));
frames[1].style.height = 'auto';
results.push(size(frames[1]));
fetch('/dimensions?' + encodeURIComponent(JSON.stringify(results)));
</script>"""


def sample(browser, host, native):
    page = browser.new_page(viewport={"width": 920, "height": 800})
    page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=PAGE))
    page.route("**/dimensions?*", lambda r: r.fulfill(status=204))
    try:
        with page.expect_request("**/dimensions?*", timeout=30000) as report:
            page.goto(host + ("welcome.html" if native else ""), wait_until="commit")
        return json.loads(unquote(urlsplit(report.value.url).query))
    finally:
        page.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        host = sys.argv[1].rstrip("/") + "/"
        expected = sample(browser, host, True)
        actual = sample(browser, host, False)
        assert actual == expected, (actual, expected)
        print("Frame dimensions match Chromium", browser.version)
        browser.close()
