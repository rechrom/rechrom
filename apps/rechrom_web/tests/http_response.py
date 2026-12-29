"""Compare Fetch and XHR metadata and progress in Chromium and the WASM Node relay."""

import argparse
import gzip
import json
import os
import subprocess
import time
from http.server import BaseHTTPRequestHandler
from pathlib import Path
from urllib.parse import unquote, urlsplit

from playwright.sync_api import sync_playwright

from iframe_referrer import serve


# Run the same script in the top document, a cross-origin iframe and a worker.
PROBE = """async function probe(base, other) {
  const results = {};
  const cases = [
    ['HEAD', base + '/head'], ['GET', base + '/empty'], ['GET', base + '/zero'],
    ['GET', base + '/unknown'], ['GET', base + '/plain'], ['GET', base + '/redir'],
    ['GET', base + '/blank'], ['GET', other + '/plain'], ['HEAD', other + '/head'],
    ['HEAD', base + '/coded-head'], ['GET', base + '/coded-tiny'],
    ['GET', other + '/plain', {mode: 'no-cors'}], ['GET', base + '/redir', {redirect: 'manual'}],
  ];
  for (const [method, url, extra] of cases) {
    const site = url.startsWith(other + '/') ? 'cross' : 'same';
    const name = [method, site, url.split('/').pop()].join(' ') + (extra ? ' filtered' : '');
    const r = await fetch(url, {method, ...extra});
    results[name] = [r.status, r.statusText, r.type, await r.text()];
    if (extra) continue;
    results[name + ' xhr'] = await new Promise(resolve => {
      const x = new XMLHttpRequest(), events = [];
      x.open(method, url);
      x.onreadystatechange = () => events.push(x.readyState);
      x.onprogress = e => events.push(['progress', e.lengthComputable, e.loaded, e.total]);
      x.onload = e => resolve([x.status, x.statusText, x.responseText, events,
                              e.lengthComputable, e.loaded, e.total]);
      x.onerror = () => resolve(['error']);
      x.ontimeout = () => resolve(['timeout']);
      x.timeout = 5000;
      x.send();
    });
  }
  return results;
}"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[3])
    parser.add_argument("--results", type=Path)
    args = parser.parse_args()
    reports = {}

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_HEAD(self):
            self.do_GET()

        def do_GET(self):
            url = urlsplit(self.path)
            status, phrase, mime = 200, None, "text/html"
            if url.path == "/":
                data = f"""<!doctype html><script>{PROBE}
                    const report = (role, data) =>
                      fetch('/report?' + encodeURIComponent(JSON.stringify([role, data])));
                    onmessage = e => {{ if (e.origin === '{other}') report('frame', e.data) }};
                    const w = new Worker('/worker');
                    w.onmessage = e => {{ report('worker', e.data); w.terminate() }};
                    probe('{base}', '{other}').then(r => report('main', r));
                    </script><iframe src="{other}/child" sandbox="allow-scripts allow-same-origin"></iframe>"""
            elif url.path == "/child":
                data = f"""<!doctype html><script>{PROBE}
                    probe('{other}', '{base}').then(r => parent.postMessage(r, '{base}'))</script>"""
            elif url.path == "/worker":
                mime = "text/javascript"
                data = f"{PROBE}; probe('{base}', '{other}').then(r => postMessage(r))"
            elif url.path == "/report":
                role, report = json.loads(unquote(url.query))
                reports[role] = report
                status, data = 204, ""
            else:
                mime = "text/plain"
                status, phrase, data = {
                    "/head": (400, "Bad Request", "result"),
                    "/coded-head": (400, "Bad Request", "result"),
                    "/coded-tiny": (429, "Too Many Requests", "x"),
                    "/empty": (204, "No Content", ""),
                    "/zero": (200, "OK", ""),
                    "/unknown": (200, "OK", "unknown"),
                    "/plain": (299, "Test: café", "yes"),
                    "/redir": (302, "Found", ""),
                    "/blank": (203, "", "ok"),
                }.get(url.path, (404, None, ""))
            self.send_response(status, phrase)
            if status == 302:
                self.send_header("Location", "/plain")
            self.send_header("Access-Control-Allow-Origin", "*")
            self.send_header("Content-Type", mime + "; charset=utf-8")
            body = data.encode()
            if url.path in ("/coded-head", "/coded-tiny"):
                body = gzip.compress(body, mtime=0)
                self.send_header("Content-Encoding", "gzip")
            if url.path != "/unknown":
                self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            if self.command != "HEAD":
                self.wfile.write(body)

    with serve(Handler) as base, serve(Handler) as other, sync_playwright() as pw:
        cmd = ["node", "examples/browser-in-browser/server.mjs", "--port", "0",
               "--url", base + "/", "--allow-origin", other]
        results = {}
        with subprocess.Popen(cmd, cwd=args.root, stdout=subprocess.PIPE, text=True) as relay:
            try:
                address = relay.stdout.readline().strip().split()[-1]
                browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
                for label, url in [("chromium", base), ("wasm", address)]:
                    reports = {}
                    page = browser.new_page()
                    page.goto(url, wait_until="domcontentloaded")
                    deadline = time.monotonic() + 90
                    while len(reports) < 3 and time.monotonic() < deadline:
                        page.wait_for_timeout(100)
                    page.close()
                    results[label] = reports
                browser.close()
            finally:
                relay.terminate()
    if args.results:
        args.results.write_text(json.dumps(results, indent=2) + "\n")
    reference = results["chromium"]
    assert set(reference) == {"main", "frame", "worker"}
    assert all(len(cases) == 24 for cases in reference.values())
    for role, cases in reference.items():
        actual = results["wasm"].get(role, {})
        for key, expected in cases.items():
            assert actual.get(key) == expected, (role, key, expected, actual.get(key))
    print("Matched 72 Fetch and XHR results in the page, cross-origin frame and worker")


if __name__ == "__main__":
    main()
