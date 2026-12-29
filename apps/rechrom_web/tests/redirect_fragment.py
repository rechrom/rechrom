"""Compare document navigation through HTTP redirects in Chromium and Rechrom Web."""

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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[3])
    parser.add_argument("--results", type=Path)
    args = parser.parse_args()
    results = {}
    # Initial fragment, first and second Location suffixes, final fragment.
    cases = {
        "inherit": ("#view%20one", "", "", "#view%20one"),
        "replace": ("#first", "#next", "", "#next"),
        "empty": ("#first", "#", "", ""),
        "clear": ("#first", "", "#", "#"),
        "last": ("#first", "", "#last", "#last"),
        "absent": ("", "", "", ""),
    }

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_GET(self):
            url = urlsplit(self.path)
            if url.path == "/":
                data = "<!doctype html>" + "".join(
                    f'<iframe src="/start/{name}{suffix}"></iframe>'
                    for name, (suffix, _, _, _) in cases.items()
                )
            elif url.path.startswith("/report/"):
                results[label]["documents"][url.path.split("/")[-1]] = json.loads(unquote(url.query))
                self.send_response(204)
                self.end_headers()
                return
            elif url.path.startswith(("/start/", "/step/", "/final/")):
                _, stage, name = url.path.split("/")
                results[label]["requests"].setdefault(name, []).append(self.path)
                if stage != "final":
                    _, first, second, _ = cases[name]
                    target = (other + "/step/" + name + first if stage == "start"
                              else base + "/final/" + name + "?page=2" + second)
                    self.send_response(302)
                    self.send_header("Location", target)
                    self.end_headers()
                    return
                data = """<!doctype html><script>
                    const name = location.pathname.split('/').pop();
                    fetch('/report/' + name + '?' + encodeURIComponent(JSON.stringify(
                        [location.href, document.URL, document.referrer])));
                </script>"""
            else:
                self.send_response(204)
                self.end_headers()
                return
            self.send_response(200)
            self.send_header("Content-Type", "text/html")
            self.end_headers()
            self.wfile.write(data.encode())

    with serve(Handler) as base, serve(Handler) as other, sync_playwright() as pw:
        cmd = ["node", "examples/browser-in-browser/server.mjs", "--port", "0",
               "--url", base + "/#parent", "--allow-origin", other]
        with subprocess.Popen(cmd, cwd=args.root, stdout=subprocess.PIPE, text=True) as relay:
            try:
                address = relay.stdout.readline().strip().split()[-1]
                browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
                for label, url in [("chromium", base + "/#parent"), ("wasm", address)]:
                    results[label] = {"requests": {}, "documents": {}}
                    page = browser.new_page()
                    page.goto(url, wait_until="domcontentloaded")
                    deadline = time.monotonic() + 90
                    while len(results[label]["documents"]) < len(cases) and time.monotonic() < deadline:
                        page.wait_for_timeout(100)
                    page.close()
                browser.close()
            finally:
                relay.terminate()
    if args.results:
        args.results.write_text(json.dumps(results, indent=2) + "\n")
    reference = results["chromium"]
    assert set(reference["documents"]) == set(cases)
    for name, (_, _, _, fragment) in cases.items():
        expected = base + "/final/" + name + "?page=2" + fragment
        assert reference["documents"][name] == [expected, expected, base + "/"]
        assert reference["requests"][name] == ["/start/" + name, "/step/" + name,
                                               "/final/" + name + "?page=2"]
    assert reference == results["wasm"], results
    print("Matched six two-hop navigations including omitted, replaced and empty fragments")


if __name__ == "__main__":
    main()
