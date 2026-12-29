"""Check the form target, referrer and history on both sides of Window load."""

import argparse
import json
import os
import subprocess
import time
from http.server import BaseHTTPRequestHandler
from pathlib import Path
from urllib.parse import parse_qs, unquote, urlsplit

from playwright.sync_api import sync_playwright

from iframe_referrer import serve


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[3])
    parser.add_argument("--results", type=Path)
    args = parser.parse_args()
    data = {}

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_GET(self):
            url = urlsplit(self.path)
            if url.path in ("/favicon.ico", "/done"):
                if url.path == "/done":
                    report["final"] = json.loads(unquote(url.query))
                self.send_response(204)
                self.end_headers()
                return
            report["requests"].append([self.path, urlsplit(self.headers.get("Referer", "")).path])
            stage = parse_qs(url.query).get("stage", ["init"])[0]
            if stage == "init":
                body = """<base href="relative/"><form action="next"><input name=stage value=early></form>
                    <script>onload=()=>{
                      sessionStorage.setItem('first',String(history.length));
                      document.querySelector('form').requestSubmit();
                    }</script>"""
            elif stage == "early":
                body = """<base href="/elsewhere/"><form action=""><input name=stage value=late></form>
                    <script>onload=()=>setTimeout(()=>{
                      sessionStorage.setItem('early',String(history.length));
                      document.querySelector('form').requestSubmit();
                    },300)</script>"""
            else:
                body = """<script>onload=()=>{
                      const first=Number(sessionStorage.getItem('first'));
                      fetch('/done?'+encodeURIComponent(JSON.stringify([
                        Number(sessionStorage.getItem('early'))-first,history.length-first,
                        location.pathname,new URL(document.referrer).pathname])));
                    }</script>"""
            payload = ("<!doctype html>" + body).encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(payload)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(payload)

    with serve(Handler) as base, sync_playwright() as pw:
        start = base + "/start"
        cmd = ["node", "examples/browser-in-browser/server.mjs", "--port", "0", "--url", start]
        with subprocess.Popen(cmd, cwd=args.root, stdout=subprocess.PIPE, text=True) as relay:
            try:
                address = relay.stdout.readline().split()[-1]
                browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
                for label, url in [("chromium", start), ("wasm", address)]:
                    report = data[label] = {"requests": []}
                    page = browser.new_page()
                    page.goto(url, wait_until="domcontentloaded")
                    deadline = time.monotonic() + 60
                    while "final" not in report and time.monotonic() < deadline:
                        page.wait_for_timeout(100)
                    page.close()
                browser.close()
            finally:
                relay.terminate()
    if args.results:
        args.results.write_text(json.dumps(data, indent=2) + "\n")
    assert data["chromium"]["final"] == [0, 1, "/relative/next", "/relative/next"]
    assert data["chromium"] == data["wasm"], data
    print("Matched relative and empty form actions, their referrers and history deltas")


if __name__ == "__main__":
    main()
