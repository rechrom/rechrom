"""Check a detached HTMLImageElement consuming a registered PNG blob in WebWasm."""

import os
import sys

from playwright.sync_api import sync_playwright


# Ordinary blob, fragment, data URL, revoked URL, fetch(), first load and
# reuse after revocation. Successful checks paint green, failures paint red.
PAGE = """
<!doctype html><style>
body { margin:0; background:white }
div { float:left; width:80px; height:80px; background:gray }
</style>
<div></div><div></div><div></div><div></div><div></div><div></div><div></div>
<script>
const png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
const bytes = Uint8Array.from(atob(png), c => c.charCodeAt(0));
const blob = new Blob([bytes], {type: 'image/png'});
const src = URL.createObjectURL(blob);
const dead = URL.createObjectURL(blob);
URL.revokeObjectURL(dead);
function result(i, ok) {
  document.querySelectorAll('div')[i].style.background = ok ? 'lime' : 'red';
}
const list = [src, src + '#fragment', 'data:image/png;base64,' + png, dead];
const images = list.map((url, i) => {
  const a = new Image();
  a.onload = () => result(i, i !== 3 && a.naturalWidth === 1);
  a.onerror = () => result(i, i === 3);
  a.src = url;
  return a;
});
fetch(src).then(r => r.blob()).then(b => result(4, b.size === bytes.length))
    .catch(() => result(4, false));
const warm = URL.createObjectURL(blob);
const first = new Image(), second = new Image();
first.onload = () => {
  result(5, first.naturalWidth === 1);
  URL.revokeObjectURL(warm);
  second.onload = () => result(6, false);
  second.onerror = () => result(6, first.naturalWidth === 1);
  second.src = warm;
};
first.onerror = () => result(5, false);
first.src = warm;
</script>"""

READ = """() => {
  const error = document.body.innerText.match(/RuntimeError:.*/);
  if (error) throw new Error(error[0]);
  const ctx = document.querySelector('canvas')?.getContext('2d');
  if (!ctx) return;
  const colors = Array.from({length: 7}, (_, i) =>
    Array.from(ctx.getImageData(40 + 80*i, 126, 1, 1).data).slice(0, 3));
  if (colors.every(([r,g,b]) => r === 0 && g === 255 && b === 0)) return colors;
}"""


def check(browser, url):
    page = browser.new_page(viewport={"width": 800, "height": 460})
    page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=PAGE))
    try:
        page.goto(url, wait_until="commit")
        print("Blob images", page.wait_for_function(READ, timeout=60000).json_value())
    finally:
        page.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        check(browser, sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8080/")
        browser.close()
