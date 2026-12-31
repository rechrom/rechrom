"""Exercise the --host-script example in Chromium with a local guest document."""

import argparse
import os
from pathlib import Path

from playwright.sync_api import sync_playwright


# The outer document owns a canvas. The button and all its event handlers
# belong to Rechrom. Only a painted color change can satisfy the assertions.
GUEST = """<!doctype html>
<title>JS host test</title>
<style>
body { margin: 0 }
button { width: 250px; height: 100px; background-color: #cccccc; border: 0 }
</style>
<body>
<script>
const button = document.createElement('button');
button.id = 'guest';
button.textContent = 'test';
document.body.appendChild(button);
let calls = 0;
var order = [];
function paint(color) { button.style.backgroundColor = color; }
</script>
<script>
if (this !== window || window !== globalThis || self !== window ||
    window !== document.defaultView || button !== document.querySelector('#guest') ||
    button !== document.getElementById('guest') || !(button instanceof HTMLButtonElement) || button.ownerDocument !== document ||
    button.style !== button.style) throw new Error('wrong window or wrapper');

// A library can temporarily replace globalThis while installing its
// exports. Generated bindings still belong to the original Window.
const savedGlobal = Object.getOwnPropertyDescriptor(window, 'globalThis');
let windowCalls = 0;
function onProbe(event) {
  if (this === window && event.currentTarget === window) ++windowCalls;
}
function removedProbe() { windowCalls += 10; }
try {
  window.globalThis = {};
  window.addEventListener('click', onProbe, true);
  window.addEventListener('click', removedProbe, true);
  delete window.globalThis;
  window.removeEventListener('click', removedProbe, true);
} finally {
  Object.defineProperty(window, 'globalThis', savedGlobal);
}

function removed() { calls += 10; }
button.addEventListener('click', removed);
button.removeEventListener('click', removed);
button.addEventListener('click', async function (e) {
  if (e.target !== this || e.currentTarget !== button || this !== button ||
      !(e instanceof MouseEvent) || e.type !== 'click') throw new Error('wrong event');
  const n = ++calls;
  if (windowCalls !== n) throw new Error('wrong window event receiver');
  await Promise.resolve();
  button.textContent = 'click ' + n;
  paint(n === 1 ? '#51449c' : '#934816');
});
// Synchronous dispatch re-enters the Wasm host from a JS stack. A
// checkpoint here would suspend JS frames or run the promise too early.
window.addEventListener('probe', () => {
  order.push(0);
  Promise.resolve().then(() => order.push(1));
});
window.dispatchEvent(new Event('probe'));
if (order.join() !== '0') throw new Error('nested microtask checkpoint');
queueMicrotask(() => order.push(2));
(async () => { await 0; order.push(3); })();
setTimeout(() => requestAnimationFrame(() => {
  if (order.join() !== '0,1,2,3') throw new Error('microtask order ' + order);
  paint('#173a30');
}), 1);
</script>"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url", nargs="?", default="http://127.0.0.1:8080/")
    parser.add_argument("--chromium", default=os.environ.get("CHROMIUM"))
    args = parser.parse_args()
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=args.chromium)
        page = browser.new_page(viewport={"width": 920, "height": 640})
        requested = set()
        errors = []
        page.on("request", lambda req: requested.add(Path(req.url).name))
        page.on("pageerror", lambda error: errors.append(str(error)))
        page.route("**/welcome.html", lambda route: route.fulfill(content_type="text/html", body=GUEST))
        page.goto(args.url, wait_until="commit")
        page.wait_for_function("document.querySelector('output')?.hidden")
        assert not page.locator("#guest").count()
        page.evaluate("""() => {
          const context = document.querySelector('canvas').getContext('2d');
          window.guestColor = () => context.getImageData(40, 135, 1, 1).data.slice(0, 3).join();
        }""")
        try:
            page.wait_for_function("guestColor() === '23,58,48'")
            assert 'scriptruntime.js' in requested, requested
            for color in ["81,68,156", "147,72,22"]:
                page.mouse.click(40, 135)
                page.mouse.move(710, 280)
                page.wait_for_function("expected => guestColor() === expected", arg=color)
            assert not errors, errors
            print(f"Chromium {browser.version} passed host script, DOM identity, jobs and two painted clicks")
        finally:
            browser.close()


if __name__ == "__main__":
    main()
