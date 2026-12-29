"""Compare explicit search events in Chromium and the built WASM browser."""

import argparse
import json
import os
import subprocess
import time
from http.server import BaseHTTPRequestHandler
from pathlib import Path
from urllib.parse import unquote, urlsplit

from playwright.sync_api import sync_playwright

from iframe_referrer import serve


# Each key starts a new observation. A posted search may run either side
# of keyup, but it must follow synchronous change/submit and their listeners.
PAGE = """<!doctype html><meta charset=utf-8>
<style>body { margin: 0; background: #bedeee } input { width: 320px; height: 60px; font: 20px sans-serif }</style>
<form><input type=search></form>
<script>
const field = document.querySelector('input');
let step = 0, events = [];
document.addEventListener('keydown', e => {
  events = [];
  ++step;
  if (step === 2) e.preventDefault();
});
document.addEventListener('input', () => events.push('input'));
document.addEventListener('change', () => events.push('change'));
document.addEventListener('submit', e => {
  e.preventDefault();
  events.push('submit');
  if (step === 3) field.type = 'text';
});
document.addEventListener('search', e => {
  events.push([e.type, e.target === field, e.bubbles, e.cancelable, field.value]);
});
document.addEventListener('keyup', () => setTimeout(() => {
  const result = [step, field.value, events];
  if (step === 3) field.type = 'search';
  if (step === 4) field.readOnly = true;
  if (step === 5) field.readOnly = false;
  fetch('/result?' + encodeURIComponent(JSON.stringify(result)));
}, 180));
</script>"""


def exercise(browser, url, wasm, reports):
    page = browser.new_page(viewport={"width": 1000, "height": 740})
    try:
        page.goto(url, wait_until="domcontentloaded")
        if wasm:
            # The browser UI may be painted before the guest page is visible.
            page.wait_for_function("""() => {
                const ctx = document.querySelector('canvas').getContext('2d');
                return ctx.getImageData(450, 225, 1, 1).data.join() === '190,222,238,255';
            }""", timeout=70000)
        page.mouse.click(80, 30 + (87 if wasm else 0))
        if wasm:
            page.wait_for_function("document.activeElement.editContext || document.activeElement.tagName === 'TEXTAREA'")
        page.keyboard.insert_text("word")
        page.wait_for_function("(document.activeElement.editContext?.text ?? document.activeElement.value) === 'word'")
        for step, key in enumerate(["Enter"] * 4 + ["Escape"] * 3, 1):
            page.keyboard.press(key)
            deadline = time.monotonic() + 8
            while len(reports) < step and time.monotonic() < deadline:
                page.wait_for_timeout(30)
            assert len(reports) == step, (wasm, step, reports)
    finally:
        page.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[3])
    parser.add_argument("--results", type=Path)
    args = parser.parse_args()
    results = {"chromium": [], "wasm": []}

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_GET(self):
            url = urlsplit(self.path)
            if url.path == "/":
                self.send_response(200)
                self.send_header("Content-Type", "text/html")
                self.end_headers()
                self.wfile.write(PAGE.encode())
                return
            if url.path == "/result":
                results[label].append(json.loads(unquote(url.query)))
            self.send_response(204)
            self.end_headers()

    with serve(Handler) as base, sync_playwright() as pw:
        cmd = ["node", "examples/browser-in-browser/server.mjs", "--port", "0", "--url", base + "/"]
        with subprocess.Popen(cmd, cwd=args.root, stdout=subprocess.PIPE, text=True) as relay:
            try:
                address = relay.stdout.readline().strip().split()[-1]
                browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
                for label, url in [("chromium", base), ("wasm", address)]:
                    exercise(browser, url, label == "wasm", results[label])
                browser.close()
            finally:
                relay.terminate()
    if args.results:
        args.results.write_text(json.dumps(results, indent=2) + "\n")
    expected = results["chromium"]
    assert expected[0][2] == ["change", "submit", ["search", True, True, False, "word"]]
    assert expected[5][2] == ["input", ["search", True, True, False, ""]]
    assert results["wasm"] == expected, results
    print("Matched seven search field keyboard actions including canceled and retyped controls")


if __name__ == "__main__":
    main()
