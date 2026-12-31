"""Check a --full-web-api build with a busy QuickJS Worker."""

import argparse
import os
import threading
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from playwright.sync_api import sync_playwright


class Handler(SimpleHTTPRequestHandler):
    def __init__(self, request, address, server):
        super().__init__(request, address, server, directory=server.sdk)

    def log_message(self, *args):
        pass

    def end_headers(self):
        self.send_header("Cross-Origin-Opener-Policy", "same-origin")
        self.send_header("Cross-Origin-Embedder-Policy", "require-corp")
        super().end_headers()

    def do_GET(self):
        mime = "text/html"
        if self.path == "/":
            body = '<canvas width="680" height="400"></canvas>'
        elif self.path == "/busy":
            body = """<!doctype html><title>Busy</title><script>
                const w = new Worker('/spin.js');
                w.onmessage = () => fetch('/entered');
                w.postMessage(1);
            </script>"""
        elif self.path == "/spin.js":
            # A queued Stop message alone cannot interrupt this task.
            mime = "text/javascript"
            body = "onmessage = () => { postMessage(1); for (;;) {} };"
        elif self.path == "/entered":
            self.server.entered.set()
            body = ""
        else:
            return super().do_GET()
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.end_headers()
        self.wfile.write(body.encode())


def check(browser, server):
    page = browser.new_page()
    page.set_default_timeout(120000)
    page.goto(f"http://127.0.0.1:{server.server_port}/")
    page.evaluate("""async () => {
        const {createBrowser} = await import('/rechrom.js');
        const canvas = document.querySelector('canvas');
        window.errors = [];
        window.app = await createBrowser({
            canvas, url: 'about:blank', mainThreadPolicy: 'dedicated',
            onTitle: title => document.title = title,
            onError: error => errors.push(String(error)),
        });
        window.shortcut = key => {
            for (const type of ['keydown', 'keyup'])
                canvas.dispatchEvent(new KeyboardEvent(type, {
                    key, code: 'Key' + key.toUpperCase(), keyCode: key.toUpperCase().charCodeAt(0),
                    ctrlKey: true, bubbles: true, cancelable: true,
                }));
        };
        window.workerOwners = async () => {
            const sample = await app.memoryStats();
            if (sample.status !== 'balanced') return null;
            const browser = ['WASI', 'Rust', 'Browser'].reduce(
                (parent, name) => parent.children.find(c => c.name === name), sample.ledger);
            return browser.children.filter(n => n.name === 'Page')
                .flatMap(p => p.children.filter(n => n.name === 'Worker'));
        };
    }""")
    try:
        page.wait_for_function("document.title.endsWith('about:blank')")
        page.evaluate("shortcut('t')")
        page.wait_for_function("document.title.endsWith('about:home')")
        page.evaluate("app.navigate(location.origin + '/busy')")
        assert server.entered.wait(120), "Worker did not enter the loop"
        server.entered.clear()
        page.wait_for_function("""async () => (await workerOwners())?.some(w =>
            w.children.some(c => c.name === 'QuickJSCallFrames' && c.bytes > 0))""")
        page.evaluate("shortcut('w')")
        page.wait_for_function("""async () => document.title.endsWith('about:blank') &&
            (await workerOwners())?.length === 0""")

        # Closing the whole instance must also interrupt a still-open tab.
        page.evaluate("app.navigate(location.origin + '/busy')")
        assert server.entered.wait(120), "Second Worker did not enter the loop"
        result = page.evaluate("""async () => {
            const pending = app.memoryStats().then(() => 'unexpected', e => e.name);
            const closed = app.dispose();
            return [closed === app.dispose(), await closed, await pending, errors];
        }""")
        assert result == [True, True, 'AbortError', []], result
    finally:
        page.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sdk", type=Path, nargs="?", default=Path("target/web"))
    parser.add_argument("--engine", choices=["chromium", "webkit"], default="chromium")
    args = parser.parse_args()
    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server, sync_playwright() as playwright:
        server.sdk = args.sdk
        server.entered = threading.Event()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        engine = getattr(playwright, args.engine)
        browser = engine.launch(executable_path=os.environ.get(args.engine.upper(), engine.executable_path))
        try:
            check(browser, server)
        finally:
            browser.close()
            server.shutdown()
