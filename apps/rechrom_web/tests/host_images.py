"""Check --minimal-web-api --images in Chromium, with and without host AVIF."""

import argparse
import base64
import os
from pathlib import Path

from playwright.sync_api import sync_playwright


ROOT = Path(__file__).resolve().parents[3]
WHITE = (ROOT / "crates/loader/image_decoders/tests/fixtures/avif-source/white_2x2.avif").read_bytes()
BLUE = base64.b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFklEQVR4nGPkijrBwMDAxMDAwMDAAAANfAEwmu8nswAAAABJRU5ErkJggg=="
)
GUEST = """<!doctype html><style>body {margin:0;background:#222}</style>
<picture><source type="image/avif" srcset="white.avif">
<img width="100" height="100" src="blue.png"></picture>
<img width="100" height="100" src="blue.png">"""


def check(browser, url, disable=None):
    host = disable is None
    page = browser.new_page(viewport={"width": 800, "height": 480})
    requests = []
    page.on("request", lambda req: requests.append(req.url))
    page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=GUEST))
    page.route("**/blue.png", lambda r: r.fulfill(content_type="image/png", body=BLUE))
    page.route("**/white.avif", lambda r: r.fulfill(content_type="image/avif", body=WHITE))
    if disable:
        def disable_api(route):
            response = route.fetch()
            route.fulfill(response=response, body=f"{disable} = undefined;\n" + response.text())
        page.route("**/rechrom/worker.js", disable_api)
    try:
        page.goto(url, wait_until="commit")
        page.wait_for_function("document.querySelector('output')?.hidden")
        page.wait_for_function("""expected => {
          const ctx = document.querySelector('canvas').getContext('2d');
          const rgb = x => ctx.getImageData(x, 130, 1, 1).data.slice(0, 3).join();
          return rgb(40) === expected && rgb(150) === '10,90,200';
        }""", arg="255,255,255" if host else "10,90,200")
        assert any(path.endswith("/white.avif") for path in requests) == host
    finally:
        page.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url", nargs="?", default="http://127.0.0.1:8080/")
    parser.add_argument("--chromium", default=os.environ.get("CHROMIUM"))
    args = parser.parse_args()
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=args.chromium)
        check(browser, args.url)
        check(browser, args.url, "self.ImageDecoder")
        check(browser, args.url, "WebAssembly.Suspending")
        print(f"Chromium {browser.version} passed AVIF, PNG and picture fallback")
        browser.close()
