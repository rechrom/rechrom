"""Link preload observes the shared CSS transfer without installing a sheet."""

import argparse
import os

from playwright.sync_api import sync_playwright


HTML = """<!doctype html><base href="/css/">
<script>
  const events = [];
  function observe(link, event) {
    events.push([link.id, event.type, link.rel, !!link.sheet, event.bubbles, event.cancelable]);
    if (link.id === 'theme') {
      link.onload = null;
      link.rel = 'stylesheet';
    }
    if (events.length === 7) {
      // Wait for the separately scheduled stylesheet load.
      const finish = () => {
        const css = getComputedStyle(document.body);
        if (!css.getPropertyValue('--theme')) return setTimeout(finish, 20);
        fetch('/done', {method:'POST', body:JSON.stringify({
          events, count:document.styleSheets.length,
          applied:css.getPropertyValue('--theme').trim(),
          idle:css.getPropertyValue('--idle').trim()
        })});
      };
      setTimeout(finish, 0);
    }
  }
</script>
<link id="theme" rel="preload" as="style" href="https://cdn.test/theme.css"
      onload="observe(this,event)">
<link id="other" rel="preload" as="style" href="https://cdn.test/theme.css"
      onload="observe(this,event)">
<link id="idle" rel="preload" as="style" href="idle.css" onload="observe(this,event)">
<link id="missing" rel="preload" as="style" href="missing.css" onerror="observe(this,event)">
<link id="denied" rel="preload" as="style" href="https://guard.test/denied.css" onerror="observe(this,event)">
<link id="nonce" rel="preload" as="style" href="https://guard.test/nonce.css" nonce="YWJj" onload="observe(this,event)">
<link rel="preload" as="style" href="print.css" media="print">
<link rel="preload" as="style" href="wrong.css" type="text/html">
<body><script>
  const changed = document.createElement('link');
  changed.id = 'changed';
  changed.rel = 'preload';
  changed.as = 'style';
  changed.href = 'old.css';
  changed.onload = event => observe(changed, event);
  document.head.appendChild(changed);
  changed.href = 'new.css';
  window.addEventListener('load', () => fetch('/ready'));
</script>"""


def host_page(browser, url):
    page = browser.new_page()
    page.route(url, lambda route: route.fulfill(
        headers={"Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp"},
        content_type="text/html", body="<canvas></canvas>",
    ))
    page.goto(url)
    return page


def check(browser, url):
    page = host_page(browser, url)
    page.evaluate("""async html => {
        const {createBrowser} = await import('/rechrom/rechrom.js');
        const gate = new Promise(resolve => { window.release = resolve; });
        window.requests = [];
        window.errors = [];
        window.app = await createBrowser({
            canvas: document.querySelector('canvas'), url: 'https://fixture.test/start',
            onError: error => errors.push(String(error)),
            transport: {async start({url, body}) {
                const path = new URL(url).pathname;
                if (path === '/start') return new Response(html, {headers: {
                    'Content-Type': 'text/html',
                    'Content-Security-Policy': "style-src 'none'; style-src-elem 'self' https://cdn.test 'nonce-YWJj'"
                }});
                if (path === '/ready') window.loaded = true;
                if (path === '/done') window.result = JSON.parse(new TextDecoder().decode(body));
                if (!path.endsWith('.css')) return new Response('ok');
                requests.push(path);
                await gate;
                const name = path.split('/').pop().slice(0, -4);
                return new Response('body{--' + name + ':yes}', {
                    status: name === 'missing' ? 404 : 200,
                    headers: {'Content-Type': 'text/css'}
                });
            }}
        });
    }""", HTML)
    try:
        # Pending CSS preloads must not block window.load or the following script.
        page.wait_for_function("window.loaded || errors.length", timeout=20000)
        assert not page.evaluate("errors")
        assert page.evaluate("requests.includes('/theme.css')")
        page.evaluate("release()")
        page.wait_for_function("window.result || errors.length", timeout=20000)
        assert not page.evaluate("errors")
        result = page.evaluate("result")
        assert sorted(result["events"]) == [
            [name, "error" if name in ("denied", "missing") else "load", "preload", False, False, False]
            for name in ("changed", "denied", "idle", "missing", "nonce", "other", "theme")
        ], result
        assert (result["count"], result["applied"], result["idle"]) == (1, "yes", ""), result
        requests = page.evaluate("requests")
        assert sorted(path for path in requests if path != "/css/old.css") == [
            "/css/idle.css", "/css/missing.css", "/css/new.css", "/nonce.css", "/theme.css"
        ], requests
    finally:
        page.evaluate("app.dispose()")
        page.close()


def check_streamed(browser, url):
    """The preload starts before the scanner can discover the consumer."""
    page = host_page(browser, url)
    page.evaluate("""async () => {
        const {createBrowser} = await import('/rechrom/rechrom.js');
        const encode = html => new TextEncoder().encode(html);
        window.requests = [];
        window.errors = [];
        let controller;
        window.app = await createBrowser({
            canvas:document.querySelector('canvas'), url:'https://fixture.test/start',
            onError: error => errors.push(String(error)),
            transport: {async start({url}) {
                const path = new URL(url).pathname;
                if (path === '/start') return new Response(new ReadableStream({
                    type: "bytes",
                    start(stream) {
                        controller = stream;
                        stream.enqueue(encode('<!doctype html><meta charset=utf-8>' +
                            '<link rel="preload" as="style" href="/theme.css">' + ' '.repeat(8192)));
                    }
                }), {headers: {'Content-Type': 'text/html; charset=utf-8'}});
                if (path === '/theme.css') {
                    requests.push(path);
                    return new Response('body {--theme: active}', {headers:{'Content-Type':'text/css'}});
                }
                if (path === '/done') window.result = new URL(url).search;
                return new Response('ok');
            }}
        });
        window.finishMarkup = () => {
            controller.enqueue(encode('<link rel="stylesheet" href="/theme.css"><body>' +
                '<script>fetch("/done?"+getComputedStyle(document.body).getPropertyValue("--theme").trim())</script>'));
            controller.close();
        };
    }""")
    try:
        page.wait_for_function("requests.length || errors.length", timeout=15000)
        assert not page.evaluate("errors")
        page.evaluate("finishMarkup()")
        page.wait_for_function("window.result || errors.length", timeout=15000)
        assert not page.evaluate("errors")
        assert page.evaluate("result") == "?active"
        assert page.evaluate("requests") == ["/theme.css"]
    finally:
        page.evaluate("app.dispose()")
        page.close()


def check_link_style(browser, url):
    """A parser link activates its existing sheet from the completion task."""
    page = host_page(browser, url)
    html = """<!doctype html>
<script>
  const events = [];
  let sheet;
  function done(event) {
    const link = event.target;
    events.push([link.id, event.type, !!link.sheet]);
    if (link.id === 'theme') {
      sheet = link.sheet;
      sheet.insertRule('body { --edit: kept }', sheet.cssRules.length);
      link.media = 'all';
    }
  }
  // The parser's sheet queue no longer owns this request.
  document.addEventListener('DOMContentLoaded', () => {
    const link = document.createElement('link');
    link.id = 'dynamic';
    link.rel = 'stylesheet';
    link.href = 'dynamic.css';
    link.onload = link.onerror = done;
    document.head.appendChild(link);
  });
  window.addEventListener('load', () => {
    events.push(['window', 'load', false]);
    const link = document.getElementById('theme');
    const snapshots = [];
    function sample() {
      const css = getComputedStyle(document.body);
      const values = ['theme', 'nested', 'print', 'edit'].map(
        name => css.getPropertyValue('--' + name).trim());
      snapshots.push([link.sheet === sheet, ...values]);
    }
    sample();
    link.media = 'print';
    sample();
    link.removeAttribute('media');
    sample();
    setTimeout(() => fetch('/done', {method:'POST', body:JSON.stringify({
      events, snapshots, count:document.styleSheets.length
    })}), 100);
  });
</script>
<link id="theme" rel="stylesheet" href="theme.css" media="print"
      onload="done(event)" onerror="done(event)">
<link id="second" rel="stylesheet" href="theme.css" media="print"
      onload="done(event)" onerror="done(event)">
<link id="missing" rel="stylesheet" href="missing.css"
      onload="done(event)" onerror="done(event)">
<link id="broken" rel="stylesheet" href="broken.css"
      onload="done(event)" onerror="done(event)">
<body>
"""
    page.evaluate("""async html => {
        const {createBrowser} = await import('/rechrom/rechrom.js');
        window.requests = [];
        window.errors = [];
        const css = {
            '/theme.css': '@import "nested.css";body{--theme:yes}@media print{body{--print:yes}}',
            '/nested.css': 'body{--nested:yes}',
            '/dynamic.css': 'body{--dynamic:yes}',
            '/broken.css': '@import "404.css";'
        };
        window.app = await createBrowser({
            canvas: document.querySelector('canvas'), url: 'https://fixture.test/start',
            onError: error => errors.push(String(error)),
            transport: {async start({url, body}) {
                const path = new URL(url).pathname;
                if (path === '/start') return new Response(html, {headers: {'Content-Type':'text/html'}});
                if (path === '/done') {
                    window.result = JSON.parse(new TextDecoder().decode(body));
                    return new Response('ok');
                }
                if (path.endsWith('.css')) requests.push(path);
                if (path === '/dynamic.css') {
                    await new Promise(resolve => window.finishDynamic = resolve);
                }
                return new Response(css[path] || '', {
                    status: path in css ? 200 : 404,
                    headers: {'Content-Type':'text/css'}
                });
            }}
        });
    }""", html)
    try:
        page.wait_for_function("!!window.finishDynamic || errors.length", timeout=20000)
        assert not page.evaluate("errors")
        page.evaluate("finishDynamic()")
        page.wait_for_function("window.result || errors.length", timeout=20000)
        assert not page.evaluate("errors")
        result = page.evaluate("result")
        assert result["events"][-1] == ["window", "load", False], result
        assert sorted(result["events"][:-1]) == [
            ["broken", "error", True], ["dynamic", "load", True], ["missing", "error", True],
            ["second", "load", True], ["theme", "load", True],
        ], result
        assert result["count"] == 5, result
        active = [True, "yes", "yes", "", "kept"]
        assert result["snapshots"] == [active, [True, "", "", "", ""], active], result
        requests = page.evaluate("requests")
        assert sorted(requests) == [
            "/404.css", "/broken.css", "/dynamic.css", "/missing.css", "/nested.css", "/theme.css"
        ], requests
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
        check(browser, args.url)
        check_streamed(browser, args.url)
        check_link_style(browser, args.url)
        browser.close()
