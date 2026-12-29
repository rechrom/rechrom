"""Check iframe Referer and document.referrer through the built Node relay."""

import os
import subprocess
import threading
import time
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import unquote, urlsplit

from playwright.sync_api import sync_playwright


@contextmanager
def serve(handler):
    with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}"
        finally:
            server.shutdown()
            thread.join()


def main():
    headers, documents = {}, {}

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_GET(self):
            url = urlsplit(self.path)
            path = url.path
            if path == "/page":
                self.send_response(200)
                body = f"""<!doctype html>
                    <iframe src="/same"></iframe>
                    <iframe src="{other}/cross"></iframe>
                    <iframe src="/omit" referrerpolicy="no-referrer"></iframe>
                    <iframe src="{other}/restricted" referrerpolicy="same-origin"></iframe>
                    <iframe src="/origin" referrerpolicy="origin"></iframe>
                    <iframe src="/redirect"></iframe>
                    <iframe src="/private-redirect"></iframe>
                    <iframe src="/same-redirect" referrerpolicy="same-origin"></iframe>
                    <iframe src="/full-redirect" referrerpolicy="unsafe-url"></iframe>
                    <iframe srcdoc="<iframe src='{first}/srcdoc'></iframe>"></iframe>
                    <iframe sandbox="allow-scripts" srcdoc="<iframe src='{first}/opaque'></iframe>"></iframe>
                    <iframe src="/nested"></iframe>"""
            elif path == "/nested":
                self.send_response(200)
                self.send_header("Referrer-Policy", "no-referrer")
                body = f"""<!doctype html><iframe src="/inherited"></iframe>
                    <iframe srcdoc="<iframe src='{first}/nested-doc'></iframe>"></iframe>
                    <iframe src="/explicit" referrerpolicy="origin"></iframe>"""
            elif path in ("/redirect", "/private-redirect", "/same-redirect", "/full-redirect"):
                self.send_response(302)
                self.send_header("Location", other + path + "-end")
                if path == "/private-redirect":
                    self.send_header("Referrer-Policy", "no-referrer")
                body = ""
            elif path in expected:
                headers[path] = self.headers.get("Referer", "")
                self.send_response(200)
                body = """<!doctype html><script>
                    fetch("/report" + location.pathname + "?" + encodeURIComponent(document.referrer));
                    </script>"""
            else:
                if path.startswith("/report/"):
                    documents[path.removeprefix("/report")] = unquote(url.query)
                self.send_response(204)
                self.end_headers()
                return
            self.send_header("Content-Type", "text/html")
            self.end_headers()
            self.wfile.write(body.encode())

    with serve(Handler) as first, serve(Handler) as other, sync_playwright() as pw:
        parent = first + "/page?v=1"
        expected = {
            "/same": parent, "/cross": first + "/", "/omit": "", "/restricted": "",
            "/origin": first + "/", "/redirect-end": first + "/", "/private-redirect-end": "",
            "/same-redirect-end": "", "/full-redirect-end": parent,
            "/srcdoc": parent, "/opaque": "", "/nested-doc": "",
            "/inherited": "", "/explicit": first + "/",
        }
        args = ["node", "examples/browser-in-browser/server.mjs", "--port", "0",
                "--url", parent + "#fragment", "--allow-origin", other]
        root = Path(__file__).resolve().parents[3]
        with subprocess.Popen(args, cwd=root, stdout=subprocess.PIPE, text=True) as relay:
            try:
                banner = relay.stdout.readline()
                if not banner:
                    raise RuntimeError("Node relay exited before listening. Check the example build.")
                address = banner.strip().split()[-1]
                browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
                page = browser.new_page()
                page.goto(address, wait_until="commit")
                # Include compilation of the full Wasm build on a cold browser.
                deadline = time.monotonic() + 90
                while documents.keys() != expected.keys() and time.monotonic() < deadline:
                    page.wait_for_timeout(100)
                browser.close()
            finally:
                relay.terminate()
        assert headers == expected, ("Referer", headers, expected)
        assert documents == expected, ("document.referrer", documents, expected)
        print(f"Matched request and document referrers for {len(expected)} iframe navigations")


if __name__ == "__main__":
    main()
