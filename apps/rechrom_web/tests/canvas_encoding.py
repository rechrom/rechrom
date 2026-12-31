"""Compare guest Canvas exports with Chromium using the standard Web example."""

import json
import os
import sys
from urllib.parse import unquote, urlsplit

from playwright.sync_api import sync_playwright


GUEST = """<!doctype html><canvas width="2" height="2"></canvas><script>
const report = data => fetch('/result?' + encodeURIComponent(JSON.stringify(data)));
const blobOf = canvas => new Promise(resolve => canvas.toBlob(resolve));
const read = blob => new Promise((resolve, reject) => {
  const reader = new FileReader();
  reader.onload = () => resolve(reader.result);
  reader.onerror = reject;
  reader.readAsDataURL(blob);
});
(async () => {
  const c = document.querySelector('canvas');
  const blank = c.toDataURL();
  const ctx = c.getContext('2d');
  ctx.fillStyle = 'rgba(255,0,0,0.5)';
  ctx.fillRect(0, 0, 1, 2);
  const png = c.toDataURL('unsupported');
  const jpeg = c.toDataURL('IMAGE/JPEG', 0.8);
  const webp = c.toDataURL('image/webp', 1);
  const order = [];
  const snapshot = new Promise(resolve => c.toBlob(blob => {
    order.push('callback');
    resolve(blob);
  }));
  ctx.clearRect(0, 0, 2, 2);
  await Promise.resolve();
  order.push('microtask');
  const blob = await snapshot;
  const offscreen = new OffscreenCanvas(2, 2);
  offscreen.getContext('2d').fillRect(0, 0, 2, 2);
  const off = await offscreen.convertToBlob({type:'image/jpeg'});
  c.width = 0;
  report({blank, png, jpeg, webp, order, snapshot:await read(blob),
          off:off.type, empty:c.toDataURL(), nullBlob:(await blobOf(c)) === null});
})().catch(e => report({error:String(e)}));
</script>"""


def exports(browser, url, guest):
    page = browser.new_page()
    page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=GUEST))
    page.route("**/result?*", lambda r: r.fulfill(status=204))
    try:
        with page.expect_request("**/result?*", timeout=60000) as pending:
            page.goto(url if guest else url + "welcome.html", wait_until="commit")
        result = json.loads(unquote(urlsplit(pending.value.url).query))
        assert "error" not in result, result
        assert result["order"] == ["microtask", "callback"]
        assert result["empty"] == "data:," and result["nullBlob"]
        assert result["off"] == "image/jpeg"
        for key in ("blank", "png", "snapshot", "jpeg", "webp"):
            mime = key if key in ("jpeg", "webp") else "png"
            assert result[key].startswith(f"data:image/{mime};base64,"), key
            result[key] = page.evaluate("""async url => {
                const img = new Image();
                img.src = url;
                await img.decode();
                const ctx = new OffscreenCanvas(2, 2).getContext('2d');
                ctx.drawImage(img, 0, 0);
                return [img.width, img.height, ...ctx.getImageData(0,0,2,2).data];
            }""", result[key])
        assert result["snapshot"] == result["png"] != result["blank"]
        return result
    finally:
        page.close()


if __name__ == "__main__":
    url = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8080/"
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        expected = exports(browser, url, False)
        actual = exports(browser, url, True)
        for key in expected:
            assert expected[key] == actual[key], (key, expected[key], actual[key])
        print("Canvas encoding matched Chromium", browser.version)
        browser.close()
