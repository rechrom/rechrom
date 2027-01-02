"""Check live collections, cross-realm calls and catchable recursion in the WASM guest."""

import argparse
import os

from playwright.sync_api import sync_playwright


HTML = """<!doctype html><body><script>
const frame = document.body.appendChild(document.createElement('iframe'));
const results = {};
function observe(name, run) {
  try { results[name] = run(); }
  catch (err) { results[name] = err.name; }
}
function test() {
  // A missing document.all makes undefined === document.all true. A
  // binding that distinguishes this legacy object then hides valid content.
  observe('all', () => {
    const all = document.all;
    const before = all.length;
    const entry = document.body.appendChild(document.createElement('div'));
    entry.id = 'entry';
    entry.hidden = undefined === document.all;
    const single = all.entry === entry && all.namedItem('entry') === entry;
    const image = document.body.appendChild(document.createElement('img'));
    image.name = 'entry';
    const both = all('entry');
    const count = both.length;
    image.remove();
    return [typeof all, Boolean(all), all == null, all === undefined,
      all === document.all, all !== frame.contentDocument.all, entry.hidden,
      all[0] === document.documentElement, all(0) === all.item('0'),
      single, count, both.length, all.length - before, all instanceof HTMLAllCollection];
  });
  // A framework may walk attributes during insertBefore's element reactions.
  // The first indexed read leaves no local retaining its Attr wrapper.
  observe('attributes', () => {
    const reads = [];
    customElements.define('x-attributes', class extends HTMLElement {
      connectedCallback() {
        const attrs = this.attributes;
        reads.push(attrs[0].name, attrs[0].name, attrs[0].value);
        attrs[0].marker = 7;
      }
    });
    const el = document.createElement('x-attributes');
    el.setAttribute('data-a', 'first');
    document.body.insertBefore(el, null);
    const attr = el.getAttributeNode('data-a');
    el.setAttribute('data-a', 'second');
    el.removeAttribute('data-a');
    el.setAttribute('data-a', 'third');
    reads.push(attr.marker, attr.ownerElement === null, attr.value, el.attributes[0] !== attr);
    const replaced = el.setAttributeNode(attr);
    reads.push(replaced.value, replaced.ownerElement === null, el.attributes[0] === attr);
    el.remove();
    return reads;
  });
  // Video caption controls read the selected option through the collection.
  observe('selection', () => {
    const select = document.createElement('select');
    select.innerHTML = '<option>A</option><optgroup label="g"><option selected>B</option></optgroup>';
    const options = select.options;
    const value = options[options.selectedIndex].value;
    options.selectedIndex = '0.9';
    const selected = select.value;
    select.selectedIndex = 1;
    select.remove(0);
    const moved = options.selectedIndex;
    options.selectedIndex = -1;
    return [value, selected, moved, select.selectedIndex, Object.hasOwn(options, 'selectedIndex')];
  });
  const child = frame.contentWindow.history;
  const replace = child.replaceState.bind(history);
  observe('replace', () => {
    replace({id: 1}, '', '/one');
    return [location.pathname, history.state.id];
  });
  observe('push', () => {
    child.pushState.call(history, {id: 2}, '', '/two');
    return [location.pathname, history.state.id, child.state];
  });
  observe('invalid', () => child.pushState.call(Object.create(History.prototype), {}, ''));
  observe('crossOrigin', () => replace(null, '', 'https://other.test/'));
  // Alternate calls and method calls well beyond the host stack's depth.
  // Locals, closures, receivers and catch handlers must survive the return.
  const tree = {delta: 2, walk(n) {
    const read = () => n;
    if (!n) throw new Error('leaf');
    try { return step(n - 1) + this.delta; }
    catch (e) { if (read() !== 1) throw e; return e.message === 'leaf' ? 2 : -1; }
  }};
  function step(n) { return tree.walk(n); }
  observe('walk', () => step(800));
  observe('overflow', function recurse() { return 1 + recurse(); });
  observe('getter', () => ({get value() {return this.value;}}).value);
  observe('native', function call() { return call.call(this); });
  // Borrowing a Window operation does not move the task to the realm
  // that provided its function. Keep the callbacks on the parent even
  // when the source frame is removed before the bound method runs.
  const other = frame.contentWindow;
  const timer = other.setTimeout.bind(window);
  const raf = other.requestAnimationFrame.bind(window);
  observe('invalidWindow', () => other.setTimeout.call({}, () => {}, 0));
  results.cancelled = true;
  const pending = setTimeout(() => { results.cancelled = false; }, 0);
  other.clearTimeout.call(window, pending);
  frame.remove();
  timer((value) => { results.timer = value; }, 0, 42);
  raf(() => { results.raf = true; });
  // A host stack trap disposes the whole browser before this task can run.
  setTimeout(() => requestAnimationFrame(() => {
    results.after = [location.pathname, history.state?.id, step(800)];
    fetch('/report', {method: 'POST', body: JSON.stringify(results)});
  }), 0);
}
setTimeout(test, 0);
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
        canvas: document.querySelector('canvas'), url: 'https://fixture.test/start',
        mainThreadPolicy: 'shared', onError: err => window.failure = String(err),
        transport: {async start({url, body}) {
          if (url === 'https://fixture.test/start')
            return new Response(html, {headers: {'Content-Type': 'text/html'}});
          if (url === 'https://fixture.test/report')
            window.result = JSON.parse(new TextDecoder().decode(body));
          return new Response(null, {status: 204});
        }}
      });
    }""", HTML)
    try:
        page.wait_for_function("window.result || window.failure", timeout=15000)
        assert not page.evaluate("window.failure"), page.evaluate("window.failure")
        result = page.evaluate("result")
        assert result == {
            "all": ["undefined", False, True, False, True, True, False,
                    True, True, True, 2, 1, 1, True],
            "attributes": ["data-a", "data-a", "first", 7, True, "second", True, "third", True, True],
            "selection": ["B", "A", 0, -1, False],
            "replace": ["/one", 1], "push": ["/two", 2, None],
            "invalid": "TypeError", "crossOrigin": "SecurityError",
            "invalidWindow": "TypeError", "cancelled": True, "timer": 42, "raf": True,
            "walk": 1600, "overflow": "RangeError", "getter": "RangeError",
            "native": "RangeError", "after": ["/two", 2, 1600],
        }, result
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
        browser.close()
