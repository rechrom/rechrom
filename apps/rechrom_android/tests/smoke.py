"""Test the installed APK through adb, a loopback HTTP page and display pixels."""

from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from io import BytesIO
import os
from pathlib import Path
import subprocess
from threading import Thread
import time

from PIL import Image


ACTIVITY = "org.rechrom.android/.MainActivity"
ADB = Path(os.environ["ANDROID_HOME"]) / "platform-tools/adb"
OUTPUT = Path(__file__).resolve().parents[3] / "target/android/screenshots"

# Same geometry and colors as the iOS BrowserTests fixture. Derive the input
# position from the rendered band so system insets and density can vary.
PAGE = """<!doctype html><meta charset=utf-8>
<meta name=viewport content="width=device-width, initial-scale=1">
<title>Rechrom Android fixture</title>
<style>
body{margin:0;background:#174adb}
input{display:block;width:80%;height:56px;font:20px sans-serif}
div{height:180px;background:#ef2b31}
input:focus+div{background:#f3a124}
input:valid+div{background:#19c951}
footer{height:2400px}
</style>
<input required><div>中文 🙂</div><footer></footer>""".encode()


class Page(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path != "/":
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(PAGE)))
        self.end_headers()
        self.wfile.write(PAGE)


def adb(*args):
    return subprocess.check_output([str(ADB), *map(str, args)], timeout=30)


def matches(pixel, rgb):
    return all(abs(value - expected) < 25 for value, expected in zip(pixel, rgb))


def wait_for(label, condition):
    deadline = time.monotonic() + 30
    while True:
        image = Image.open(BytesIO(adb("exec-out", "screencap", "-p"))).convert("RGB")
        result = condition(image)
        if result or time.monotonic() >= deadline:
            path = OUTPUT / f"{label}.png"
            image.save(path)
            if not result:
                raise RuntimeError(f"Expected {label}, see {path}")
            print(label, path)
            return result
        time.sleep(0.2)


def panel(image):
    x = image.width // 2
    rows = [y for y in range(image.height)
            if matches(image.getpixel((x, y)), (239, 43, 49))]
    if len(rows) >= 100:
        return x, rows[0], rows[-1] - rows[0] + 1, image.height


def exercise(port):
    adb("shell", "am", "start", "-W", "-n", ACTIVITY, "-a",
        "android.intent.action.VIEW", "-d", f"http://127.0.0.1:{port}/")
    x, top, height, screen = wait_for("loaded", panel)
    sample = x, top + height // 3
    adb("shell", "input", "tap", x, top - round(28 * height / 180))
    wait_for("focused", lambda im: matches(im.getpixel(sample), (243, 161, 36)))
    adb("shell", "input", "text", "hello")
    wait_for("edited", lambda im: matches(im.getpixel(sample), (25, 201, 81)))
    adb("shell", "input", "tap", *sample)
    # Wait for the page, including the surface previously behind the IME.
    wait_for("expanded", lambda im: matches(im.getpixel((x, screen * 4 // 5)), (23, 74, 219)))
    adb("shell", "input", "swipe", x, screen * 4 // 5, x, screen // 5, 350)
    wait_for("scrolled", lambda im: matches(im.getpixel(sample), (23, 74, 219)))


def main():
    OUTPUT.mkdir(parents=True, exist_ok=True)
    with ThreadingHTTPServer(("127.0.0.1", 0), Page) as server:
        Thread(target=server.serve_forever, daemon=True).start()
        try:
            port = int(adb("reverse", "tcp:0", f"tcp:{server.server_port}").strip())
            try:
                exercise(port)
            finally:
                adb("reverse", "--remove", f"tcp:{port}")
        finally:
            server.shutdown()


if __name__ == "__main__":
    main()
