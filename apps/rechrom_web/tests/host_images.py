"""Exercise WebImageProvider through Rechrom's rendered pixels."""

import argparse
import base64
import os
from pathlib import Path
import struct

from playwright.sync_api import sync_playwright


ROOT = Path(__file__).resolve().parents[3]
JPEG = (ROOT / "crates/loader/image_decoders/tests/fixtures/jpeg-source/sampling-2-baseline.jpg").read_bytes()
# Simple lossy 35x19 WebP. Repeating one-pixel red, green, blue and yellow
# stripes encoded at quality 80, without an extended header or ICC profile.
WEBP = base64.b64decode(
    "UklGRtoAAABXRUJQVlA4IM4AAAAQCgCdASojABMAPmUoj0WkIqEarfwAQAZEsxnAv//P9v+4BHfw0EokkA/G"
    "ClAen/m/8/M/gH8A3wD/AdYB+gHr/9X/boKxBof9pN/wAUE4ADhHC24aTM8GAADOP16jKliROrr6gdPVikIv"
    "/8LDdlt2nXqqM7o9UMtUK1RlHSArC/tEJLGtUW0ULTRNDH/+SkiJAXtxaka+fEIsyuE/bSyyoE9XQ91ut3jy"
    "26rI1yxTmV+vOPR6+XqaL47osITTRv5PsOj/MUmP4v+CwAAAAA=="
)
WHITE = (ROOT / "crates/loader/image_decoders/tests/fixtures/avif-source/white_2x2.avif").read_bytes()
BLUE = base64.b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFklEQVR4nGPkijrBwMDAxMDAwMDAAAANfAEwmu8nswAAAABJRU5ErkJggg=="
)
ANIMATED = base64.b64decode(
    "R0lGODlhAgACAPAAAP8AAAAAACH/C05FVFNDQVBFMi4wAwEAAAAh+QQAFAAAACwAAAAAAgACAAACAoRRACH5BAAUAAAALAAAAAACAAIAgAD/AAAAAAIChFEAOw=="
)
# Keep the same two 2x2 patches, with 66 frames on a 1024x1024 canvas.
# Materializing all composited frames together exceeds the 256 MiB limit.
FRAME_START = ANIMATED.index(b"\x21\xf9\x04")
LARGE_ANIMATION = (ANIMATED[:6] + struct.pack("<HH", 1024, 1024) + ANIMATED[10:FRAME_START]
                   + ANIMATED[FRAME_START:-1] * 33 + b";")
# A 2x2 blue BGRA bitmap with a separate padded AND mask and a (1, 1) hotspot.
DIB = struct.pack("<IiiHH6I", 40, 2, 4, 1, 32, 0, 16, 0, 0, 0, 0) + bytes([200, 90, 10, 255]) * 4 + bytes(8)
CURSOR = struct.pack("<HHHBBBBHHII", 0, 2, 1, 2, 2, 0, 0, 1, 1, len(DIB), 22) + DIB
# Only entry two should reach the host. Its PNG starts after both entries.
ICON = (struct.pack("<HHH", 0, 1, 2)
        + struct.pack("<BBBBHHII", 1, 1, 0, 0, 1, 32, 4, 38)
        + struct.pack("<BBBBHHII", 2, 2, 0, 0, 1, 32, len(BLUE), 42) + bytes(4) + BLUE)
GUEST = """<!doctype html><style>body {margin:0;background:#222}img{width:100px;height:100px}</style>
<picture><source type="image/avif" srcset="white.avif">
<img src="blue.png"></picture><img src="blue.png"><img src="blue.ico"><img src="blue.cur"><img src="anim.gif">"""


def check_still_rgb(browser, url):
    """Compare saturated 4:2:0 edges against the browser's image pipeline."""
    page = browser.new_page(viewport={"width": 800, "height": 480})
    try:
        expected = page.evaluate("""async sources => {
          const canvas = document.createElement('canvas');
          canvas.width = 70;
          canvas.height = 19;
          const ctx = canvas.getContext('2d', {willReadFrequently:true});
          for (const [index, src] of sources.entries()) {
            const image = new Image();
            image.src = src;
            await image.decode();
            ctx.drawImage(image, 35 * index, 0);
          }
          return [...ctx.getImageData(0, 0, 70, 19).data];
        }""", ["data:image/jpeg;base64," + base64.b64encode(JPEG).decode(),
               "data:image/webp;base64," + base64.b64encode(WEBP).decode()])
        guest = """<!doctype html><style>body{margin:0}img{vertical-align:top}</style>
            <img src="still.jpg"><img src="still.webp">"""
        page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=guest))
        page.route("**/still.jpg", lambda r: r.fulfill(content_type="image/jpeg", body=JPEG))
        page.route("**/still.webp", lambda r: r.fulfill(content_type="image/webp", body=WEBP))
        page.goto(url, wait_until="commit")
        page.wait_for_function("document.querySelector('output')?.hidden")
        page.wait_for_function("""() => {
          const ctx = document.querySelector('canvas').getContext('2d');
          return [0,35].every(x => {
            const p = ctx.getImageData(x, 86, 35, 1).data;
            return p.some((v,i) => i % 4 === 0 && v !== p[i+1] && v !== p[i+2]);
          });
        }""")
        actual = page.evaluate("""() => [...document.querySelector('canvas').getContext('2d')
            .getImageData(0, 86, 70, 19).data]""")
        for x, label in [(0, "JPEG"), (35, "WebP")]:
            changed = sum(actual[i:i+4] != expected[i:i+4]
                          for y in range(19) for i in range((70*y+x)*4, (70*y+x+35)*4, 4))
            assert not changed, f"{label} differs from the HTML image in {changed} pixels"
    finally:
        page.close()


def check(browser, url, *, canvas=False, avif=True):
    page = browser.new_page(viewport={"width": 800, "height": 480})
    requests = []
    page.on("request", lambda req: requests.append(req.url))
    guest = GUEST
    if not canvas:
        guest += """<img id=large src="large.gif"
            style="position:absolute;left:510px;top:0;width:1024px;height:1024px;display:none">
            <script>document.addEventListener('click', () => {
                document.getElementById('large').style.display = 'block';
            });</script>"""
        page.route("**/large.gif", lambda r: r.fulfill(content_type="image/gif", body=LARGE_ANIMATION))
    page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=guest))
    page.route("**/blue.png", lambda r: r.fulfill(content_type="image/png", body=BLUE))
    page.route("**/blue.ico", lambda r: r.fulfill(content_type="image/x-icon", body=ICON))
    page.route("**/blue.cur", lambda r: r.fulfill(content_type="image/x-icon", body=CURSOR))
    page.route("**/anim.gif", lambda r: r.fulfill(content_type="image/gif", body=ANIMATED))
    page.route("**/white.avif", lambda r: r.fulfill(content_type="image/avif", body=WHITE))

    def disable_api(route):
        response = route.fetch()
        prefix = "WebAssembly.Suspending = WebAssembly.promising = undefined;\n"
        if canvas:
            prefix += "self.ImageDecoder = undefined;\n"
        if not avif:
            prefix += """const bitmap = self.createImageBitmap;
            self.createImageBitmap = blob => blob.type === 'image/avif'
                ? Promise.reject(new Error('No AVIF')) : bitmap(blob);
            """
        route.fulfill(response=response, body=prefix + response.text())

    page.route("**/rechrom/worker.js", disable_api)
    page.route("**/rechrom/images.js", disable_api)
    try:
        page.goto(url, wait_until="commit")
        page.wait_for_function("document.querySelector('output')?.hidden")
        page.wait_for_function("""expected => {
          const ctx = document.querySelector('canvas').getContext('2d');
          const rgb = x => ctx.getImageData(x, 130, 1, 1).data.slice(0, 3).join();
          return rgb(40) === expected && [150,250,350].every(x => rgb(x) === '10,90,200')
            && rgb(450) === '255,0,0';
        }""", arg="255,255,255" if avif else "10,90,200")
        if not canvas:
            page.wait_for_function("""() => document.querySelector('canvas').getContext('2d')
                .getImageData(450,130,1,1).data[1] === 255""")
            page.mouse.click(180, 130)
            for color in ("255,0,0", "0,255,0"):
                page.wait_for_function("""color => document.querySelector('canvas').getContext('2d')
                    .getImageData(510, 86, 1, 1).data.slice(0, 3).join() === color""", arg=color)
        assert any(path.endswith("/white.avif") for path in requests) == avif
        # When AVIF is unavailable the picture and the adjacent img select
        # the same resource. Both draw the blue pixels from one request.
        assert sum(path.endswith("/blue.png") for path in requests) == 1, requests
    finally:
        page.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url", nargs="?", default="http://127.0.0.1:8080/")
    parser.add_argument("--chromium", default=os.environ.get("CHROMIUM"))
    args = parser.parse_args()
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=args.chromium)
        check_still_rgb(browser, args.url)
        check(browser, args.url)
        check(browser, args.url, canvas=True)
        check(browser, args.url, canvas=True, avif=False)
        print(f"Chromium {browser.version} passed JPEG/WebP RGB, WebCodecs, animation, Canvas, ICO/CUR and picture fallback")
        browser.close()
