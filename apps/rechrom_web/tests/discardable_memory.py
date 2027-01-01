"""Check Web discardable pool injection, idle collection and the no-pool fallback."""

import argparse
import os

from playwright.sync_api import sync_playwright


def check(browser, url, options, expected):
    page = browser.new_page(viewport={"width": 900, "height": 880})
    page.route(url, lambda route: route.fulfill(
        headers={"Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp"},
        content_type="text/html", body='<style>*{margin:0}</style><canvas style="width:900px;height:880px"></canvas>',
    ))
    try:
        page.goto(url)
        page.evaluate("""async options => {
            const {createBrowser} = await import('./rechrom/rechrom.js');
            const canvas = document.querySelector('canvas');
            const source = new OffscreenCanvas(768, 768);
            const ctx = source.getContext('2d');
            ctx.fillStyle = '#08a644';
            ctx.fillRect(0, 0, 768, 768);
            const jpeg = await source.convertToBlob({type: 'image/jpeg'});
            window.errors = [];
            window.app = await createBrowser({
                canvas, ...options, initialHeapMiB: 64, url: 'https://fixture.test/image',
                onError: e => errors.push(String(e)),
                transport: { async start({url}) {
                    if (url.endsWith('green.jpg')) return new Response(jpeg);
                    return new Response('<!doctype html><img src="/green.jpg">', {
                        headers: {'content-type': 'text/html'},
                    });
                }},
            });
            window.green = () => {
                const [r, g, b] = canvas.getContext('2d').getImageData(400, 250, 1, 1).data;
                return r < 14 && g > 160 && g < 172 && b > 60 && b < 78;
            };
            window.imageBytes = async () => {
                const sum = node => (node.name === 'ImagePixels' ? node.liveBytes : 0) +
                    node.children.reduce((total, child) => total + sum(child), 0);
                const report = await app.memoryStats();
                if (report.status !== 'balanced') throw Error(report.status);
                return sum(report.heap);
            };
        }""", options)
        page.wait_for_function("green()")
        # A 768x768 RGBA decode is 2.25 MiB. A 1 MiB pool must permit
        # the locked draw, then reclaim it on the policy retry. Omitting
        # the pool releases it as soon as the last reference goes away.
        page.wait_for_function("async bytes => (await imageBytes()) === bytes", arg=expected, polling=100)
        assert page.evaluate('green() && errors.length === 0')
        page.evaluate('app.dispose()')
    finally:
        page.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url", nargs="?", default="http://127.0.0.1:8080/")
    parser.add_argument("--chromium", default=os.environ.get("CHROMIUM"))
    args = parser.parse_args()
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=args.chromium)
        check(browser, args.url, {}, 768 * 768 * 4)
        check(browser, args.url, {"discardableMemoryMiB": 0}, 0)
        check(browser, args.url, {"discardableMemoryMiB": 1}, 0)
        browser.close()
