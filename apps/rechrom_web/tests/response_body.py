"""Check the Web adapter's bounded pulls and partial reads through a real script load."""
import argparse
import os

from playwright.sync_api import sync_playwright


def check(browser, url):
    page = browser.new_page()
    page.route(url, lambda route: route.fulfill(
        headers={"Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp"},
        content_type="text/html", body="<canvas></canvas>",
    ))
    page.goto(url)
    page.evaluate("""async () => {
        const {createBrowser} = await import('./rechrom/rechrom.js');
        window.reads = [];
        window.errors = [];
        window.app = await createBrowser({
            canvas: document.querySelector('canvas'), url: 'https://fixture.test/',
            onError: error => errors.push(String(error)),
            transport: {async start({url}) {
                const {pathname} = new URL(url);
                if (pathname === '/') return new Response(
                    `<!doctype html><script src="/broken.js" onerror="fetch('/rejected')"></script>
                     <script src="/large.js"></script>`,
                    {headers:{'Content-Type':'text/html'}});
                if (pathname === '/ok') window.done = true;
                if (pathname === '/rejected') window.rejected = true;
                if (pathname === '/partial') errors.push('ran failed script');
                if (pathname === '/broken.js') {
                    // A complete-looking prefix must never execute after a failed close.
                    let sent = false;
                    const body = new ReadableStream({type:'bytes', pull(controller) {
                        if (sent) return controller.error(new Error('incomplete body'));
                        sent = true;
                        controller.enqueue(new TextEncoder().encode('fetch("/partial")'));
                    }});
                    return new Response(body, {headers:{'Content-Type':'text/javascript'}});
                }
                if (pathname !== '/large.js') return new Response(null, {status:204});
                const script = new TextEncoder().encode(
                    '/*' + 'x'.repeat(1024 * 1024) + '*/fetch("/ok");');
                let offset = 0;
                const body = new ReadableStream({type:'bytes', pull(controller) {
                    const request = controller.byobRequest;
                    const limit = request.view.byteLength;
                    // Leave the comment opener split across the first two pulls.
                    const count = offset ? Math.min(limit, script.length - offset) : 1;
                    request.view.set(script.subarray(offset, offset + count));
                    reads.push([limit, count]);
                    offset += count;
                    request.respond(count);
                    if (offset === script.length) controller.close();
                }});
                return new Response(body, {headers:{'Content-Type':'text/javascript'}});
            }},
        });
    }""")
    page.wait_for_function('(window.done && window.rejected) || errors.length')
    pulls, errors = page.evaluate('[reads, errors]')
    assert not errors, errors
    assert pulls[0][1] == 1
    # The wasm32 pipe limit is independent of the 1 MiB loading task budget.
    assert max(limit for limit, _ in pulls) == 512 * 1024, pulls
    assert len(pulls) == 4, pulls
    page.evaluate('app.dispose()')
    page.close()
    print('Buffered script executed after bounded short reads', pulls)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url", nargs="?", default="http://127.0.0.1:8080/")
    args = parser.parse_args()
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        check(browser, args.url)
        browser.close()
