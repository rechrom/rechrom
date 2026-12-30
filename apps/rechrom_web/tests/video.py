"""Check WebCodecs through the guest player, including seek and rendered pixels."""

import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from playwright.sync_api import sync_playwright

from meta_charset import SDK, serve


GUEST = """<!doctype html><style>body {margin:0} video {width:480px;height:270px}</style>
<video muted playsinline></video><script>
const video = document.querySelector('video');
const fail = reason => fetch('/failure?' + encodeURIComponent(reason));
video.onerror = () => fail(video.error.message);
video.ontimeupdate = async () => {
    if (video.currentTime < 0.25) return;
    video.ontimeupdate = null;
    video.pause();
    const time = video.currentTime;
    await fetch('/red');
    if (!video.paused || video.currentTime !== time) return fail('pause');
    video.onseeked = async () => {
        if (video.currentTime !== 2 || !video.paused) return fail('seek');
        await fetch('/blue');
        video.play().catch(fail);
    };
    video.currentTime = 2;
};
video.onended = () => fetch('/ended');
if (!video.canPlayType('video/mp4; codecs="avc1.4D401E"')) fail('H.264 unavailable');
video.src = '/movie.mp4';
video.play().catch(fail);
</script>"""


START = """async ([html, bytes]) => {
    const {createBrowser} = await import('/rechrom.js');
    const canvas = document.body.appendChild(document.createElement('canvas'));
    canvas.style.cssText = 'width:750px;height:520px';
    window.pixel = () => canvas.getContext('2d').getImageData(220, 225, 1, 1).data;
    window.app = await createBrowser({
        canvas, url: location.origin + '/player',
        onError: error => window.failure = String(error),
        transport: {async start({url}) {
            const {pathname, search} = new URL(url);
            if (pathname === '/player') return new Response(html, {headers:{'Content-Type':'text/html'}});
            if (pathname === '/movie.mp4') return new Response(Uint8Array.from(bytes),
                {headers:{'Content-Type':'video/mp4', 'Content-Length':String(bytes.length)}});
            if (pathname === '/failure') window.failure = decodeURIComponent(search);
            if (pathname === '/red' || pathname === '/blue') {
                await new Promise(resolve => { window.resume = resolve; window.stage = pathname; });
            }
            if (pathname === '/ended') window.stage = pathname;
            return new Response('', {status:200});
        }}
    });
}"""


def check(page, base, movie):
    page.goto(base)
    page.evaluate(START, [GUEST, list(movie)])
    for stage, channel in (("/red", 0), ("/blue", 2), ("/ended", 2)):
        page.wait_for_function("""([stage, channel]) => window.failure ||
            (window.stage === stage && pixel()[channel] > 200 && pixel()[2 - channel] < 40)""",
                               arg=[stage, channel], timeout=60000)
        assert not page.evaluate("window.failure"), page.evaluate("window.failure")
        if stage != "/ended":
            page.evaluate("resume()")
    page.evaluate("app.dispose()")


def main():
    with TemporaryDirectory() as directory:
        path = Path(directory) / "movie.mp4"
        subprocess.run([
            "ffmpeg", "-loglevel", "error",
            "-f", "lavfi", "-i", "color=red:size=160x90:rate=24:duration=1.5",
            "-f", "lavfi", "-i", "color=blue:size=160x90:rate=24:duration=1.5",
            "-filter_complex", "[0][1]concat=n=2:v=1:a=0", "-an", "-c:v", "libx264",
            "-profile:v", "main", "-g", "12", "-bf", "3", "-movflags", "+faststart", str(path),
        ], check=True)
        with serve(SDK) as base, sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=os.getenv("CHROMIUM"))
            check(browser.new_page(), base, path.read_bytes())
            browser.close()
    print("Verified H.264 playback, pause, seek, rendered pixels and end of stream.")


if __name__ == "__main__":
    main()
