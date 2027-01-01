"""Check lazy frame registration and scrolling against Chromium."""

import os
import sys
from urllib.parse import urlsplit

from playwright.sync_api import sync_playwright


PAGE = """<!doctype html>
<style>
body { margin: 0; height: 10800px }
iframe { display:block; width: 240px; height: 100px }
#far { position:absolute; top:10000px }
</style>
<iframe loading="lazy" src="near.html"></iframe>
<iframe loading="lazy" src="far.html" id="far"></iframe>
<script>
addEventListener("message", e => {
  if (e.data === "near") {
    fetch("/before-scroll").then(() => scrollTo(0, 9800));
  }
  if (e.data === "far") fetch("/loaded-far");
});
</script>"""


def sample(browser, host, native):
    page = browser.new_page(viewport={"width": 800, "height": 514 if native else 600})
    requests = []

    def respond(route):
        path = urlsplit(route.request.url).path
        requests.append(path)
        if path.endswith(".html"):
            name = path[1:-5]
            route.fulfill(content_type="text/html", body=(
                f'<!doctype html><script>parent.postMessage("{name}", "*")</script>'
            ))
        else:
            route.fulfill(status=204)

    page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=PAGE))
    for path in ("near.html", "far.html", "before-scroll", "loaded-far"):
        page.route("**/" + path, respond)
    try:
        with page.expect_response("**/loaded-far", timeout=30000):
            page.goto(host + ("welcome.html" if native else ""), wait_until="commit")
        return requests
    finally:
        page.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        host = sys.argv[1].rstrip("/") + "/"
        expected = sample(browser, host, True)
        assert expected == ["/near.html", "/before-scroll", "/far.html", "/loaded-far"], expected
        actual = sample(browser, host, False)
        assert actual == expected, (actual, expected)
        print("Lazy iframe navigation matches Chromium", browser.version)
        browser.close()
