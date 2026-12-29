"""Compare submission cancellation before and after the form task is queued."""

import argparse
import json
import os
import subprocess
import time
from http.server import BaseHTTPRequestHandler
from pathlib import Path
from urllib.parse import urlsplit

from playwright.sync_api import sync_playwright

from iframe_referrer import serve


# Record actual resource requests separately from the final documents. A
# superseded request must not be counted as a successful cancellation.
CASES = {
    "after": "form.submit(); form.remove()",
    "during": "form.addEventListener('formdata', () => form.remove()); form.submit()",
    "stop": "form.submit(); window.stop()",
    "next": "window.stop(); form.requestSubmit()",
    "replace": "form.submit(); form.action = '/new/replace'; form.submit()",
    "normal": "form.requestSubmit()",
}
EXPECTED = sorted(["old/after", "old/next", "new/replace", "old/normal"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[3])
    parser.add_argument("--results", type=Path)
    args = parser.parse_args()
    observations = {}

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_GET(self):
            path = urlsplit(self.path).path
            route, _, name = path[1:].partition("/")
            if path == "/":
                markup = "".join(f'<iframe src="/start/{case}"></iframe>' for case in CASES)
            elif route == "start":
                markup = f"""<form action="/old/{name}"><input name=q value=blue></form>
                <script>
                  const form = document.querySelector('form');
                  onload = () => setTimeout(() => {{
                    try {{ {CASES[name]} }}
                    catch (error) {{ fetch('/errors/{name}/' + error.name) }}
                    fetch('/executed/{name}');
                  }}, 200);
                </script>"""
            elif route in ("old", "new"):
                record["requests"].append(self.path)
                markup = f"<script>onload = () => fetch('/landed{path}')</script>"
            else:
                if route in ("landed", "executed", "errors"):
                    record[route].append(name)
                self.send_response(204)
                self.end_headers()
                return
            body = ("<!doctype html>" + markup).encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(body)

    with serve(Handler) as base, sync_playwright() as pw:
        cmd = ["node", "examples/browser-in-browser/server.mjs", "--port", "0", "--url", base + "/"]
        with subprocess.Popen(cmd, cwd=args.root, stdout=subprocess.PIPE, text=True) as relay:
            try:
                address = relay.stdout.readline().split()[-1]
                browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
                for label, url in [("chromium", base), ("wasm", address)]:
                    record = observations[label] = dict(requests=[], landed=[], executed=[], errors=[])
                    page = browser.new_page()
                    page.goto(url, wait_until="domcontentloaded")
                    deadline = time.monotonic() + 100
                    while time.monotonic() < deadline:
                        if len(record["executed"]) == len(CASES) and len(record["landed"]) >= len(EXPECTED):
                            break
                        page.wait_for_timeout(100)
                    page.wait_for_timeout(2200)
                    page.close()
                    for values in record.values():
                        values.sort()
                    if args.results:
                        args.results.write_text(json.dumps(observations, indent=2) + "\n")
                browser.close()
            finally:
                relay.terminate()
    assert observations["chromium"] == dict(
        executed=sorted(CASES), errors=[], landed=EXPECTED,
        requests=sorted(f"/{name}?q=blue" for name in EXPECTED),
    ), observations
    assert observations["wasm"] == observations["chromium"], observations
    print("Matched six form actions, four requests and four completed navigations")


if __name__ == "__main__":
    main()
