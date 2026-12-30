"""Check the HTTP charset, HTML tokenizer and worker decoder together."""

import argparse
import os
from http.server import SimpleHTTPRequestHandler
from pathlib import Path

from playwright.sync_api import sync_playwright

from iframe_referrer import serve


class SDK(SimpleHTTPRequestHandler):
    def __init__(self, *args):
        super().__init__(*args, directory=Path(__file__).resolve().parents[3] / "target/web")

    def end_headers(self):
        self.send_header("Cross-Origin-Opener-Policy", "same-origin")
        self.send_header("Cross-Origin-Embedder-Policy", "require-corp")
        super().end_headers()

    def log_message(self, *args):
        pass


START = """async resources => {
    const {createBrowser} = await import('/rechrom.js');
    window.reports = {};
    window.app = await createBrowser({
        canvas: document.body.appendChild(document.createElement('canvas')),
        url: location.origin + '/0', initialHeapMiB: 64,
        onError: e => window.failure = String(e),
        transport: {async start({url}) {
            const {pathname, search} = new URL(url);
            if (pathname === '/report') {
                const [path, encoding, title] = JSON.parse(decodeURIComponent(search.slice(1)));
                reports[path] = [encoding, title];
                return new Response('');
            }
            if (!(pathname in resources)) return new Response('', {status: 404});
            const [mime, chunks] = resources[pathname];
            let next = 0;
            const body = new ReadableStream({type: 'bytes', pull(controller) {
                controller.enqueue(Uint8Array.from(chunks[next++]));
                if (next === chunks.length) controller.close();
            }});
            return new Response(body, {headers: {'Content-Type': mime}});
        }}
    });
}"""

REPORT = b"""<script>fetch('/report?' + encodeURIComponent(JSON.stringify(
    [location.pathname, document.characterSet, document.title])));</script>"""


def check(page, base, cases):
    page.goto(base)
    resources = {f"/{i}": [mime, [list(c) for c in chunks + [REPORT]]]
                 for i, (mime, chunks, _) in enumerate(cases)}
    resources["/classic.js"] = ["text/javascript", [list('document.title += "中文";'.encode("gbk"))]]
    page.evaluate(START, resources)
    for i, (_, _, expected) in enumerate(cases):
        path = f"/{i}"
        if i:
            page.evaluate("url => app.navigate(url)", base + path)
        page.wait_for_function("p => window.failure || reports[p]", arg=path, timeout=60000)
        assert not page.evaluate("window.failure"), page.evaluate("window.failure")
        actual = page.evaluate("p => reports[p]", path)
        assert actual == expected, (i, actual, expected)
        print(*actual, flush=True)
    page.evaluate("app.dispose()")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--engine", choices=["chromium", "webkit"], default="chromium")
    args = parser.parse_args()
    title = "<title>小游戏</title>"
    gbk = title.encode("gbk")
    meta = b"<meta charset=gb2312>"
    # Split the pragma, BOM and a double-byte character across separate reads.
    cases = [
        ("text/html", [b'<meta content="text/html; CHARSET = gb23',
                       b'12" http-equiv="Content-Type">', gbk[:8], gbk[8:]], ["GBK", "小游戏"]),
        ("text/html", [b'<!--<meta charset=utf-8>--><script>"<meta charset=utf-8>"</script>',
                       b'<meta content="charset=utf-8"><meta charset=invalid>', meta, gbk],
         ["GBK", "小游戏"]),
        ("text/html; charset=utf-8", [meta, title.encode()], ["UTF-8", "小游戏"]),
        ("text/html; charset=gbk", [b"\xef", b"\xbb", b"\xbf", meta, title.encode()], ["UTF-8", "小游戏"]),
        ("text/html", [meta, gbk, b'<script src="/classic.js"></script>'], ["GBK", "小游戏中文"]),
        ("text/html; charset=utf-8", [title.encode(), b'<script charset="gbk" src="/classic.js"></script>'],
         ["UTF-8", "小游戏中文"]),
    ]
    with serve(SDK) as base, sync_playwright() as pw:
        browser = getattr(pw, args.engine).launch(executable_path=os.getenv(args.engine.upper()))
        check(browser.new_page(), base, cases)
        browser.close()


if __name__ == "__main__":
    main()
