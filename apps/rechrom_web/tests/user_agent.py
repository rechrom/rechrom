"""Exercise the per-instance User-Agent through the Web SDK and guest QuickJS."""

import argparse
import os
import threading
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

from playwright.sync_api import sync_playwright


GUEST = """<!doctype html><title>Identity</title>
<script>
const fields = [navigator.userAgent, navigator.appVersion,
    (navigator.userAgentData?.brands || []).map(item => item.brand).join(',')];
location.replace('/result?' + fields.map((v, i) => i + '=' + encodeURIComponent(v)).join('&'));
</script>"""

# A private, in-memory HTTP transport lets the test observe what Rechrom
# prepares independently of the outer browser's Fetch header policies.
START = """async ({guest, options}) => {
  const {createBrowser} = await import('/rechrom.js');
  window.reports = [];
  window.failure = '';
  window.app = await createBrowser({
    canvas: document.querySelector('canvas'), url: location.origin + '/guest',
    initialHeapMiB: 64, ...options,
    onError: error => window.failure = String(error),
    transport: {
      async start({url, headers}) {
        const path = new URL(url).pathname;
        if (path === '/guest') window.sent = Object.fromEntries(headers);
        if (path === '/result') window.reports.push({url, sent: window.sent});
        return new Response(path === '/guest' ? guest : 'Done',
            {headers: {'Content-Type':'text/html; charset=utf-8'}});
      }
    }
  });
}"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sdk", type=Path, nargs="?", default=Path("target/web"))
    parser.add_argument("--chromium", default=os.environ.get("CHROMIUM"))
    args = parser.parse_args()

    class Handler(SimpleHTTPRequestHandler):
        def __init__(self, *params):
            super().__init__(*params, directory=args.sdk)

        def end_headers(self):
            self.send_header("Cross-Origin-Opener-Policy", "same-origin")
            self.send_header("Cross-Origin-Embedder-Policy", "require-corp")
            super().end_headers()

        def log_message(self, *args):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server, sync_playwright() as pw:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        browser = pw.chromium.launch(executable_path=args.chromium)
        page = browser.new_page()
        page.goto(f"http://127.0.0.1:{server.server_port}/")
        page.evaluate("document.body.replaceChildren(document.createElement('canvas'))")
        page.on("pageerror", lambda error: print(error, flush=True))
        page.evaluate(r"""async () => {
            const {createBrowser} = await import('/rechrom.js');
            for (const userAgent of [null, 5, '', ' ', ' A', 'A\r\nB', 'A\0B', '雪']) {
              try { await createBrowser({userAgent}); }
              catch (e) { if (e instanceof TypeError && e.message.includes('userAgent')) continue; }
              throw Error('Expected userAgent validation');
            }
        }""")
        for options in [{}, {"userAgent": "Demo/1"}, {"userAgent": "Reader/1.0", "mainThreadPolicy": "shared"}]:
            page.evaluate(START, {"guest": GUEST, "options": options})
            page.wait_for_function("window.failure || window.reports.length", timeout=60000)
            assert not page.evaluate("failure"), page.evaluate("failure")
            report = page.evaluate("reports[0]")
            fields = parse_qs(urlsplit(report["url"]).query, keep_blank_values=True)
            agent = fields["0"][0]
            assert agent == report["sent"]["user-agent"], report
            assert fields["1"][0] == agent[8:], fields
            if options:
                assert agent == options["userAgent"], agent
                assert "sec-ch-ua" not in report["sent"], report
                assert "Rechrom" not in fields["2"][0], fields
            else:
                assert " Rechrom/" in agent, agent
                assert '"Rechrom"' in report["sent"]["sec-ch-ua"], report
            print("Matched guest and transport", agent, flush=True)
            page.evaluate("app.dispose()")
        browser.close()
        server.shutdown()


if __name__ == "__main__":
    main()
