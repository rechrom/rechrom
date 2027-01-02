"""Compare the hosted QuickJS currency provider with the same Chromium's Intl."""

import argparse
import os

from playwright.sync_api import sync_playwright


SAMPLES = """() => [
  ['en-US', 'usd', 1234.5],
  ['de-DE', 'EUR', 1234.5],
  ['zh-CN', 'CNY', 12.5],
  ['ja-JP', 'JPY', 1234.5],
  ['en-US', 'KWD', 12.3456],
  ['en-US', 'CAD', -12, {currencySign:'accounting'}],
  ['en-US', 'CAD', 12, {currencyDisplay:'narrowSymbol'}],
  ['fr-FR', 'USD', 1, {currencyDisplay:'name'}],
  ['en-US', 'USD', 1234.5, {currencyDisplay:'code', useGrouping:false}],
  ['en-US', 'USD', 99.99, {maximumFractionDigits:0}],
  ['en-US', 'JPY', 12, {minimumFractionDigits:3}],
  ['en-US', 'USD', 3500, {notation:'compact'}],
  ['en-US', 'USD', -Infinity],
  ['en-US', 'USD', NaN],
  ['en-US', undefined, 1],
  ['en-US', 'UK', 1],
  ['en-US', 'A0B', 1],
  ['en-US', 'USD', 1, {currencyDisplay:'invalid'}],
  ['en-US', 'USD', 1, {currencySign:'invalid'}]
].map(([locale, currency, value, extra]) => {
  try {
    const opts = {style:'currency', currency, ...extra};
    const nf = new Intl.NumberFormat(locale, opts);
    const r = nf.resolvedOptions();
    return [nf.format(value), value.toLocaleString(locale, opts),
      nf.formatToParts(value).map(p => [p.type, p.value]),
      r.currency, r.currencyDisplay, r.currencySign,
      r.minimumFractionDigits, r.maximumFractionDigits];
  } catch (e) { return e.name; }
})"""


def check(browser, url):
    page = browser.new_page()
    page.route(url, lambda r: r.fulfill(
        headers={"Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp"},
        content_type="text/html", body="<canvas></canvas>",
    ))
    page.goto(url)
    expected = page.evaluate(SAMPLES)
    assert expected[0][0] == "$1,234.50"
    html = """<!doctype html><script>
        fetch('/report', {method:'POST', body:JSON.stringify((%s)())})
    </script>""" % SAMPLES
    try:
        page.evaluate("""async html => {
          const {createBrowser} = await import('/rechrom/rechrom.js');
          window.app = await createBrowser({
            canvas: document.querySelector('canvas'), url: 'https://fixture.test/',
            onError: err => window.failure = String(err),
            transport: {async start({url, body}) {
              if (url === 'https://fixture.test/')
                return new Response(html, {headers:{'Content-Type':'text/html'}});
              if (url === 'https://fixture.test/report')
                window.result = JSON.parse(new TextDecoder().decode(body));
              return new Response(null, {status:204});
            }}
          });
        }""", html)
        page.wait_for_function("window.result || window.failure", timeout=20000)
        assert not page.evaluate("window.failure"), page.evaluate("window.failure")
        result = page.evaluate("result")
        assert result == expected, (result, expected)
        return result
    finally:
        page.evaluate("window.app?.dispose()")
        page.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url", nargs="?", default="http://127.0.0.1:8080/")
    parser.add_argument("--chromium", default=os.environ.get("CHROMIUM"))
    args = parser.parse_args()
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=args.chromium)
        print("Currency cases", len(check(browser, args.url)))
        browser.close()
