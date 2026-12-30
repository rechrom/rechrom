"""A closed tab leaves shared code cache and GC pages, but no live Page branch."""

import argparse
import os

from playwright.sync_api import sync_playwright


def check(browser, url):
    page = browser.new_page(viewport={"width": 800, "height": 600})
    page.route(url, lambda route: route.fulfill(
        headers={"Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp"},
        content_type="text/html", body='<canvas style="width:780px;height:580px" tabindex="0"></canvas>',
    ))
    page.goto(url)
    page.evaluate("""async () => {
        const {createBrowser} = await import('/rechrom/rechrom.js');
        const canvas = document.querySelector('canvas');
        window.errors = [];
        window.app = await createBrowser({
            canvas, url: 'about:blank', mainThreadPolicy: 'shared',
            onError: e => errors.push(String(e)), onTitle: t => document.title = t,
            transport: { async start({url}) {
                const js = url.endsWith('/script.js');
                const body = js ? 'window.payload = "' + 'a'.repeat(256 * 1024) + '";' :
                    '<!doctype html><script src="/script.js"></script><p>Heap accounting</p>';
                return {status:200, headers:[['content-type', js ? 'text/javascript' : 'text/html']],
                    body:new Response(body).body};
            }}
        });
        canvas.focus();
        window.sample = async () => {
            const {heap, instance, wasiHeap} = await app.memoryStats();
            const bytes = name => instance.children.find(c => c.name === name)?.liveBytes;
            return { rust: heap.liveBytes, scoped: instance.liveBytes, pages: instance.children.filter(c => c.name === 'Page').map(c => c.id),
                cache: bytes('CodeCache'), arena: bytes('LayoutHeap'), canvas: bytes('Canvas'),
                wasiHeap };
        };
        window.poll = setInterval(async () => { window.last = await sample(); }, 100);
    }""")
    try:
        page.wait_for_function("() => document.title.endsWith('about:blank') && window.last?.canvas > 0 && last.pages.length === 2 && last.wasiHeap.skiaNetUsableBytes > 0")
        before = page.evaluate("sample()")
        page.keyboard.press("Control+t")
        page.wait_for_function("document.title.endsWith('about:home')")
        page.evaluate("app.navigate('https://fixture.test/')")
        page.wait_for_function("() => last.cache > 0 && last.pages.length === 3")
        page.locator("canvas").focus()
        page.keyboard.press("Control+w")
        page.wait_for_function("""ids => {
            const s = last;
            return document.title.endsWith('about:blank') && String(ids) === String(s.pages);
        }""", arg=before["pages"])
        after = page.evaluate("sample()")
        assert before["cache"] == 0 and after["cache"] > 0, (before["cache"], after["cache"])
        assert after["arena"] > 0
        for view in (before, after):
            wasi = view["wasiHeap"]
            assert wasi["usableBytes"] >= view["rust"] >= view["scoped"] > 0
            assert 0 < wasi["skiaNetUsableBytes"] < wasi["usableBytes"], view
        assert not page.evaluate("errors")
    finally:
        page.evaluate("clearInterval(poll); app.dispose()")
        page.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url", nargs="?", default="http://127.0.0.1:8080/")
    parser.add_argument("--chromium", default=os.environ.get("CHROMIUM"))
    args = parser.parse_args()
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=args.chromium)
        check(browser, args.url)
        browser.close()
