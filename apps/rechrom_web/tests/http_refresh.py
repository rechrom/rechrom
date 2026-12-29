"""Compare HTTP Refresh, meta refresh and script navigation on loopback."""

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


# Each entry supplies a response header and/or markup in a separate document.
PAGES = {
    "header": ("0; url=/next/header", ""),
    "meta": (None, """<meta http-equiv=refresh content="0; url='/next/meta'">"""),
    "dynamic": (None, """<script>window.onload=()=>setTimeout(()=>{
        const m=document.createElement('meta');
        m.setAttribute('http-equiv','refresh');
        document.head.appendChild(m);
        m.content='0;url=/next/dynamic';
    },200)</script>"""),
    "script": (None, "<script>location.replace('/next/script')</script>"),
    "noscript": (None, "<noscript><meta http-equiv=refresh content='0;url=/next/noscript'></noscript>"),
    "earlier": ("1;url=/next/late", "<meta http-equiv=ReFrEsH content='0.9;URL=/next/earlier'>"),
    "invalid": (None, "<meta http-equiv=refresh content='bad;url=/next/invalid'>"),
    "base": (None, "<base href='/next/'><meta http-equiv=refresh content='0, URL = base'>"),
}
EXPECTED = sorted(set(PAGES) - {"invalid", "noscript"})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[3])
    parser.add_argument("--results", type=Path)
    args = parser.parse_args()
    results = {}

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_GET(self):
            path = urlsplit(self.path).path
            refresh = None
            if path == "/":
                markup = "<!doctype html>" + "".join(
                    f'<iframe src="/start/{name}"></iframe>' for name in PAGES
                )
            elif path.startswith("/start/"):
                name = path.split("/")[-1]
                current["start"].append(name)
                refresh, content = PAGES[name]
                markup = f"<!doctype html><head>{content}</head><body>Source</body>"
            elif path.startswith("/next/"):
                current["end"].append([path.split("/")[-1], urlsplit(self.headers.get("Referer", "")).path])
                markup = "<!doctype html>Arrived"
            else:
                self.send_response(204)
                self.end_headers()
                return
            body = markup.encode()
            self.send_response(200)
            if refresh:
                self.send_header("Refresh", refresh)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(body)

    with serve(Handler) as base, sync_playwright() as pw:
        cmd = ["node", "examples/browser-in-browser/server.mjs", "--port", "0", "--url", base + "/"]
        with subprocess.Popen(cmd, cwd=args.root, stdout=subprocess.PIPE, text=True) as relay:
            try:
                addr = relay.stdout.readline().split()[-1]
                browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
                for label, url in [("chromium", base), ("wasm", addr)]:
                    current = results[label] = {"start": [], "end": []}
                    page = browser.new_page()
                    page.goto(url, wait_until="domcontentloaded")
                    deadline = time.monotonic() + 90
                    while time.monotonic() < deadline and len(current["end"]) < len(EXPECTED):
                        page.wait_for_timeout(100)
                    # The displaced one-second header timer must not navigate later.
                    page.wait_for_timeout(1800)
                    page.close()
                    for values in current.values():
                        values.sort()
                    if args.results:
                        args.results.write_text(json.dumps(results, indent=2) + "\n")
                browser.close()
            finally:
                relay.terminate()
    assert results["chromium"]["start"] == sorted(PAGES)
    assert results["chromium"]["end"] == [[k, "/start/" + k] for k in EXPECTED]
    assert results["wasm"] == results["chromium"], results
    print("Matched eight frame loads, six navigations and their referrers")


if __name__ == "__main__":
    main()
