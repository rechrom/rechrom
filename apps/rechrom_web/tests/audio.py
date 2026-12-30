"""Check host output and, in the full preset, guest Web Audio resampling."""

import argparse
import base64
import os
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory

from playwright.sync_api import sync_playwright

from meta_charset import SDK, serve


GUEST = """<!doctype html><style>body{margin:0}button{width:500px;height:300px;background:#ff4488}</style>
<button>Play</button><audio src="/tone"></audio>
<script>
const audio = document.querySelector('audio');
const report = (name, result) => fetch('/' + name + '?' + encodeURIComponent(JSON.stringify(result)));
const fail = reason => report('failure', String(reason));
audio.onerror = () => fail(audio.error.message);
audio.onended = () => report('ended', audio.currentTime);
document.querySelector('button').onclick = () => audio.play().catch(fail);
if (typeof OfflineAudioContext === 'undefined') {
    report('playbackOnly', true);
} else (async () => {
    const context = new OfflineAudioContext(1, 1, 32000);
    const data = await (await fetch('/tone')).arrayBuffer();
    const buffer = await context.decodeAudioData(data);
    const peak = buffer.getChannelData(0).reduce((peak, sample) => Math.max(peak, sample), 0);
    await report('decoded', [buffer.sampleRate, buffer.numberOfChannels, buffer.duration, peak]);
    try {
        await context.decodeAudioData(new Uint8Array([1,2,3]).buffer);
        fail('accepted malformed audio');
    } catch (error) {
        await report('invalid', error.name);
    }
})().catch(fail);
</script>"""


START = """async ([html, data]) => {
    const {createBrowser} = await import('/rechrom.js');
    const bytes = Uint8Array.from(atob(data), c => c.charCodeAt(0));
    const canvas = document.body.appendChild(document.createElement('canvas'));
    canvas.style.cssText = 'width:750px;height:520px';
    // Observe samples sent to the real host output. The old silent device
    // advanced currentTime and fired ended even though no samples arrived.
    const connect = AudioNode.prototype.connect;
    AudioNode.prototype.connect = function(destination, ...args) {
        if (destination instanceof AudioDestinationNode && this.context instanceof AudioContext) {
            if (!window.meter) {
                window.host = this.context;
                window.meter = host.createAnalyser();
                const samples = new Float32Array(meter.fftSize);
                function measure() {
                    meter.getFloatTimeDomainData(samples);
                    if (samples.some(v => Math.abs(v) > 0.01)) window.audible = true;
                    else if (host.state !== 'closed') requestAnimationFrame(measure);
                }
                requestAnimationFrame(measure);
            }
            connect.call(this, meter);
        }
        return connect.call(this, destination, ...args);
    };
    window.app = await createBrowser({
        canvas, url: location.origin + '/player', onError: error => window.failure = String(error),
        transport: { async start({url}) {
            const {pathname, search} = new URL(url);
            if (pathname === '/player') return new Response(html, {headers: {'Content-Type':'text/html'}});
            if (pathname === '/tone') return new Response(bytes, {headers: {
                'Content-Type': 'audio/mp4', 'Content-Length': String(bytes.length),
            }});
            window[pathname.slice(1)] = JSON.parse(decodeURIComponent(search.slice(1)));
            return new Response('');
        }}
    });
}"""


def check(page, base, data, full):
    page.goto(base)
    page.evaluate(START, [GUEST, base64.b64encode(data).decode()])
    page.wait_for_function("""() => window.failure || ((window.invalid || window.playbackOnly) &&
        document.querySelector('canvas').getContext('2d').getImageData(190,210,1,1).data[1] === 68)""")
    assert not page.evaluate("window.failure"), page.evaluate("window.failure")
    if full:
        rate, channels, duration, peak = page.evaluate("decoded")
        assert rate == 32000 and channels == 2 and 0.8 < duration < 1 and peak > 0.01
        assert page.evaluate("invalid") == "EncodingError"
    else:
        assert page.evaluate("window.playbackOnly")
    page.locator("canvas").click(position={"x": 190, "y": 210})
    page.wait_for_function("window.failure || (window.ended > 0.8 && window.audible)")
    assert not page.evaluate("window.failure"), page.evaluate("window.failure")
    page.evaluate("app.dispose()")
    page.wait_for_function("host.state === 'closed'")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full-web-api", action="store_true", help="require guest Web Audio")
    args = parser.parse_args()
    with TemporaryDirectory() as directory, serve(SDK) as origin, sync_playwright() as pw:
        path = Path(directory) / "tone.m4a"
        browser = pw.chromium.launch(executable_path=os.getenv("CHROMIUM"))
        for codec in ("aac", "alac"):
            subprocess.run([
                "ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i",
                "sine=frequency=530:sample_rate=48000:duration=0.85", "-ac", "2", "-c:a", codec, str(path),
            ], check=True)
            page = browser.new_page()
            check(page, origin, path.read_bytes(), args.full_web_api)
            page.close()
            print(f"Verified {codec} playback, host audio samples and cleanup.")
        browser.close()
