"""Check that switching tabs presents the selected Surface even after eviction."""

import argparse
import os
import threading
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from playwright.sync_api import sync_playwright


# A title change alone can precede the toolbar frame that embeds this tab.
# Check the actual displayed pixel on every switch, including the first one
# back to a tab beyond the five saved frames.
HOST = """<!doctype html>
<style>*{margin:0} canvas{display:block;width:100vw;height:100vh}</style>
<canvas></canvas>
<script type="module">
import {createBrowser} from './rechrom.js';
const canvas = document.querySelector('canvas');
window.failure = '';
window.app = await createBrowser({
    canvas, url: location.origin + '/tab/0',
    onTitle: title => window.locationTitle = title,
    onError: error => window.failure = String(error),
});
window.shows = index => {
    const [r, g, b] = canvas.getContext('2d').getImageData(
        canvas.width / 2, canvas.height / 2, 1, 1).data;
    return r === 40 + index * 20 && g === 88 && b === 121;
};
// The first tab starts at x=12. Its left SVG shoulder occupies the
// bottom 12 rows of the strip only while the first tab is selected.
// Compare the inside of the arc with the adjacent strip background.
window.firstTabShoulder = () => {
    const ctx = canvas.getContext('2d');
    const red = x => ctx.getImageData(x, 37, 1, 1).data[0];
    return red(10) !== red(1);
};
// Read the blue arc in the first tab without sending input or asking
// Rechrom to redraw. A stationary spinner keeps the same pixel mask.
window.firstTabArc = () => {
    const {data} = canvas.getContext('2d').getImageData(16, 10, 24, 25);
    const pixels = [];
    for (let i = 0; i < data.length; i += 4)
        if (data[i + 2] > data[i] + 55) pixels.push(i);
    return pixels.join();
};
window.shortcut = key => {
    const code = key === 'Tab' ? key : 'Key' + key.toUpperCase();
    for (const type of ['keydown', 'keyup'])
        canvas.dispatchEvent(new KeyboardEvent(type, {
            key, code, keyCode: key === 'Tab' ? 9 : key.toUpperCase().charCodeAt(0),
            ctrlKey: true, bubbles: true, cancelable: true,
        }));
};
</script>"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sdk", type=Path, nargs="?", default=Path("target/web"))
    parser.add_argument("--chromium", default=os.environ.get("CHROMIUM"))
    args = parser.parse_args()
    requested = threading.Event()
    release = threading.Event()

    class Handler(SimpleHTTPRequestHandler):
        def __init__(self, *params):
            super().__init__(*params, directory=args.sdk)

        def log_message(self, *args):
            pass

        def end_headers(self):
            self.send_header("Cross-Origin-Opener-Policy", "same-origin")
            self.send_header("Cross-Origin-Embedder-Policy", "require-corp")
            super().end_headers()

        def do_GET(self):
            if self.path == "/":
                html = HOST
            elif self.path.startswith("/tab/"):
                if self.path == "/tab/0?slow":
                    requested.set()
                    if not release.wait(60):
                        return
                index = int(self.path[5:].split("?")[0])
                html = f"""<!doctype html><title>Tab {index}</title>
                    <div style="height:200vh;background:rgb({40 + index * 20},88,121)"></div>"""
            else:
                return super().do_GET()
            self.send_response(200)
            self.send_header("Content-Type", "text/html")
            self.end_headers()
            self.wfile.write(html.encode())

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server, sync_playwright() as playwright:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        browser = playwright.chromium.launch(executable_path=args.chromium)
        page = browser.new_page(viewport={"width": 480, "height": 780})
        page.on("pageerror", lambda error: print(error, flush=True))
        page.goto(f"http://127.0.0.1:{server.server_port}/")

        def wait(condition, index):
            page.wait_for_function(f"i => window.failure || ({condition})", arg=index, timeout=20000)
            error = page.evaluate("window.failure")
            if error:
                raise AssertionError(error)

        wait("window.shows?.(i)", 0)
        wait("firstTabShoulder()", 0)
        # Switch away before the main resource commits. The toolbar's own
        # CSS animation must keep advancing with a static foreground page.
        page.evaluate("app.navigate(location.origin + '/tab/0?slow')")
        assert requested.wait(20)
        for index in range(1, 6):
            page.evaluate("shortcut('t')")
            wait("window.locationTitle?.includes('about:home')", index)
            page.evaluate("i => app.navigate(location.origin + '/tab/' + i)", index)
            wait("shows(i)", index)
            if index == 1:
                wait("firstTabArc()", index)
                page.wait_for_timeout(1000)
                page.evaluate("window.arcs = new Set()")
                wait("firstTabArc() && arcs.add(firstTabArc()).size >= 4", index)
                release.set()
                wait("!firstTabArc() && shows(i)", index)
                # Inserting the new tab and hiding the old shoulder happen
                # together. Switching back and forth can mask stale boxes.
                assert not page.evaluate("firstTabShoulder()"), "inactive tab retained its shoulder"
        for turn in range(36):
            page.evaluate("shortcut('Tab')")
            wait("shows(i)", turn % 6)
        for index in reversed(range(5)):
            page.evaluate("shortcut('w')")
            wait("shows(i)", index)
        page.evaluate("app.dispose()")
        browser.close()
        server.shutdown()


if __name__ == "__main__":
    main()
