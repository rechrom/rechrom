"""Exercise same-origin ResizeObserver targets across Window and Document owners."""

import argparse
import os

from playwright.sync_api import sync_playwright


HTML = """<!doctype html><body><script>
const report = value => fetch('/report', {method:'POST', body:JSON.stringify(value)});
const elements = [], documents = [], entries = [], rounds = [];
const state = {rounds, errors:[]};
window.onerror = message => { state.errors.push(message); };
try {
  const observer = new ResizeObserver(batch => {
    const row = [];
    for (const e of batch) {
      const i = elements.indexOf(e.target);
      entries.push([i, e]);
      row.push([i, e.target.ownerDocument === documents[i],
                e.borderBoxSize[0].inlineSize, e.contentRect.height]);
    }
    rounds.push(row);
    if (rounds.length === 1) {
      observer.unobserve(elements[1]);
      requestAnimationFrame(() => {
        for (const element of elements) element.style.width = '112px';
      });
    } else if (rounds.length === 2) {
      observer.disconnect();
      for (const element of elements) element.style.width = '133px';
      requestAnimationFrame(() => requestAnimationFrame(() => {
        state.saved = entries.every(([i, e]) => e.target === elements[i]);
        state.sameDocument = frame.contentDocument === documents[2];
        report(state);
      }));
    }
  });
  // Use one observer and three separate node arenas. The final target is
  // created in the parent, then adopted into the shadow tree's iframe.
  const plain = document.body.appendChild(document.createElement('iframe'));
  const shadow = document.body.appendChild(document.createElement('div'))
    .attachShadow({mode:'closed'});
  const frame = document.createElement('iframe');
  frame.src = 'about:blank';
  shadow.appendChild(frame);
  state.ready = [plain.contentDocument.readyState, frame.contentDocument.readyState];
  documents.push(document, plain.contentDocument, frame.contentDocument);
  documents.forEach((doc, i) => {
    const box = (i === 2 ? document : doc).createElement('div');
    box.style.cssText = 'width:' + (50 + i * 10) + 'px;height:19px;border:2px solid';
    doc.body.appendChild(box);
    elements.push(box);
    observer.observe(box);
    observer.observe(box, {box:'border-box'});
  });
  state.css = elements[2].style.cssText;
} catch (error) {
  report({failure:String(error)});
}
</script>"""


def check(browser, url):
    page = browser.new_page()
    page.route(url, lambda r: r.fulfill(
        headers={"Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp"},
        content_type="text/html", body="<canvas></canvas>",
    ))
    page.goto(url)
    page.evaluate("""async html => {
      const {createBrowser} = await import('/rechrom/rechrom.js');
      window.app = await createBrowser({
        canvas: document.querySelector('canvas'), url: 'https://fixture.test/',
        onError: error => window.failure = String(error),
        transport: {async start({url, body}) {
          if (url === 'https://fixture.test/')
            return new Response(html, {headers:{'Content-Type':'text/html'}});
          if (url === 'https://fixture.test/report')
            window.result = JSON.parse(new TextDecoder().decode(body));
          return new Response(null, {status:204});
        }}
      });
    }""", HTML)
    try:
        page.wait_for_function("window.result || window.failure", timeout=20000)
        assert not page.evaluate("window.failure"), page.evaluate("window.failure")
        result = page.evaluate("result")
        assert result == {
            "ready": ["complete", "complete"],
            "rounds": [
                [[0, True, 54, 19], [1, True, 64, 19], [2, True, 74, 19]],
                [[0, True, 116, 19], [2, True, 116, 19]],
            ],
            "errors": [], "sameDocument": True, "saved": True,
            "css": "width: 70px; height: 19px; border: 2px solid;",
        }, result
    finally:
        page.evaluate("app.dispose()")
        page.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url", nargs="?", default="http://127.0.0.1:8080/")
    parser.add_argument("--chromium", default=os.environ.get("CHROMIUM"))
    args = parser.parse_args()
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=args.chromium)
        check(browser, args.url)
        browser.close()
