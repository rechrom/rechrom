"""A parser pause must not delay admitted script preloads or let them execute early."""

import argparse
import os

from playwright.sync_api import sync_playwright


HTML = """<!doctype html><title>Before</title><base href="/assets/">
<link rel="preload" as="script" href="first.js" nonce="YWJj">
<link rel="preload" as="script" href="first.js" nonce="YWJj">
<link rel="preload" as="script" href="unused.js" nonce="YWJj">
<link rel="preload" as="script" href="dynamic.js" nonce="YWJj">
<link rel="preload" as="script" href="denied.js" nonce="wrong">
<link rel="preload" as="script" href="print.js" media="print" nonce="YWJj">
<script nonce="YWJj" src="gate.js"></script>
<script nonce="YWJj" src="first.js"></script>
<script nonce="YWJj">
  const script = document.createElement('script');
  script.src = 'dynamic.js';
  script.setAttribute('nonce', 'YWJj');
  document.head.appendChild(script);
</script>"""


# No link hints here. Only the scanner can start later scripts while
# gate.js is pending. A denied element cannot consume an admitted preload.
SCANNED = """<!doctype html><title>Before</title>
<script nonce="YWJj" src="/assets/gate.js"></script>
<script nonce="wrong" src="/assets/denied.js"></script>
<script nonce="wrong" src="/assets/first.js"></script>
<script nonce="YWJj" src="/assets/first.js"></script>
<script nonce="YWJj" src="/assets/dynamic.js"></script>"""


# A ready async task can run just as the parser reaches its next script.
# There is no later network response or timer to wake the paused parser.
ASYNC = """<!doctype html><title>Before</title>
<script nonce="YWJj" src="/assets/gate.js"></script>
<script nonce="YWJj" async src="/assets/first.js"></script>
<script nonce="YWJj">
  window.addEventListener('load', () => fetch('/report?' + encodeURIComponent(document.title)));
</script>"""


# PrepareScript leaves empty parser elements unstarted. A later src
# assignment can consume a preload, even after the window load event.
LATE_SOURCE = """<!doctype html><title>Before</title>
<link rel="preload" as="script" href="/assets/first.js" nonce="YWJj">
<link rel="preload" as="script" href="/assets/dynamic.js" nonce="YWJj">
<script nonce="YWJj" src="/assets/gate.js"></script>
<script nonce="YWJj" id="first" defer></script>
<script nonce="YWJj" id="next"></script>
<script nonce="YWJj" id="space"> </script>
<script nonce="YWJj" id="empty-src" src=""></script>
<script nonce="YWJj">
  window.addEventListener('load', () => {
    document.getElementById('space').src = '/assets/space.js';
    document.getElementById('empty-src').src = '/assets/restarted.js';
    const first = document.getElementById('first');
    first.addEventListener('load', () => {
      document.getElementById('next').src = '/assets/dynamic.js';
    });
    first.src = '/assets/first.js';
  });
</script>"""


# Default-mode classic scripts can be embedded from an allowed CDN.
CDN = """<!doctype html><title>Before</title>
<script src="/assets/gate.js"></script>
<script src="https://other.fixture.test/assets/denied.js"></script>
<script src="https://cdn.fixture.test/assets/first.js"></script>
<script src="/assets/dynamic.js"></script>"""


def check(browser, url, html, names, policy="script-src 'nonce-YWJj' 'strict-dynamic'",
          expected_title="Before gate first dynamic"):
    page = browser.new_page()
    page.route(url, lambda route: route.fulfill(
        headers={"Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp"},
        content_type="text/html", body="<canvas></canvas>",
    ))
    page.goto(url)
    page.evaluate("""async ([html, policy]) => {
        const {createBrowser} = await import('/rechrom/rechrom.js');
        window.requests = [];
        window.errors = [];
        window.app = await createBrowser({
            canvas: document.querySelector('canvas'),
            url: 'https://fixture.test/start', mainThreadPolicy: 'shared',
            onError: error => errors.push(String(error)),
            transport: {async start({url}) {
                const {pathname, search} = new URL(url);
                if (pathname === '/start') return new Response(html, {headers: {
                    'Content-Type': 'text/html',
                    'Content-Security-Policy': policy
                }});
                if (pathname === '/report') {
                    window.result = decodeURIComponent(search.slice(1));
                    return new Response('ok');
                }
                if (!pathname.endsWith('.js')) return new Response('', {status: 404});
                requests.push(pathname);
                if (pathname === '/assets/gate.js') {
                    await new Promise(done => { window.release = done; });
                }
                const name = pathname.split('/').pop().slice(0, -3);
                let source = "document.title += ' " + name + "';";
                if (name === 'dynamic') source += "fetch('/report?' + encodeURIComponent(document.title));";
                return new Response(source, {headers: {'Content-Type': 'text/javascript'}});
            }}
        });
    }""", [html, policy])
    try:
        expected = sorted(f"/assets/{name}.js" for name in names)
        page.wait_for_function("n => window.release && requests.length >= n", arg=len(names), timeout=15000)
        assert sorted(page.evaluate("requests")) == expected
        page.evaluate("window.release()")
        page.wait_for_function("window.result || errors.length", timeout=15000)
        assert not page.evaluate("errors")
        assert page.evaluate("result") == expected_title
        assert sorted(page.evaluate("requests")) == expected
    finally:
        page.evaluate("app.dispose()")
        page.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url", nargs="?", default="http://127.0.0.1:8080/")
    parser.add_argument("--chromium", default=os.environ.get("CHROMIUM"))
    args = parser.parse_args()
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=args.chromium)
        check(browser, args.url, HTML, ["gate", "first", "dynamic", "unused"])
        check(browser, args.url, SCANNED, ["gate", "first", "dynamic"])
        check(browser, args.url, ASYNC, ["gate", "first"], expected_title="Before gate first")
        check(browser, args.url, LATE_SOURCE, ["gate", "first", "dynamic"])
        check(browser, args.url, CDN, ["gate", "first", "dynamic"],
              "script-src 'self' https://cdn.fixture.test")
        browser.close()
