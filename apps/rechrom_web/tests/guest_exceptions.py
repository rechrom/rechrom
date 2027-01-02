"""Check live collections, cross-realm calls and catchable recursion in the WASM guest."""

import argparse
import os

from playwright.sync_api import sync_playwright


HTML = """<!doctype html><body>
<form name="reviewForm"><input name="date"><select name="time"></select></form>
<script>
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
  // LocalWindowProxy::NamedItemAdded/Removed. Document wraps a single
  // form, a live DocumentNameCollection, or the iframe's content window.
  observe('documentNames', () => {
    const d = document, form = d.reviewForm, img = d.createElement('img');
    const out = [form === d.forms[0], form.date === form.firstChild, form.time === form.lastChild];
    img.id = 'imageOnly';
    d.body.appendChild(img);
    out.push('imageOnly' in d);
    img.name = 'reviewForm';
    const both = d.reviewForm;
    out.push(d.imageOnly === img, both instanceof HTMLCollection, d.reviewForm === both,
      both.length, both[0] === form, both[1] === img);
    img.name = 'otherName';
    out.push(both.length, d.reviewForm === form, d.otherName === img);
    img.removeAttribute('name');
    out.push('imageOnly' in d, 'otherName' in d);
    img.remove();
    form.name = 'getElementsByName';
    const prop = Object.getOwnPropertyDescriptor(d, form.name);
    d.getElementsByName = 1;
    out.push(prop.value === form, prop.enumerable, prop.configurable, prop.writable,
      d.getElementsByName === form, 'reviewForm' in d);
    form.remove();
    out.push(typeof d.getElementsByName, both.length);
    frame.setAttribute('name', 'reviewFrame');
    out.push(d.reviewFrame === frame.contentWindow);
    frame.removeAttribute('name');
    out.push('reviewFrame' in d);
    return out;
  });
  // A detached form owns its radios. Move a nested checked input
  // between two detached owners and then remove it from both.
  observe('formRadios', () => {
    const form = document.createElement('form'), other = document.createElement('form');
    const radio = '<input type="radio" name="g" checked>';
    form.innerHTML = radio;
    other.innerHTML = radio;
    const a = form.firstChild, b = other.firstChild;
    const box = document.createElement('div');
    box.innerHTML = '<div>' + radio + '</div>';
    const c = box.firstChild.firstChild;
    const state = () => [a.checked, b.checked, c.checked];
    const states = [state()];
    form.appendChild(box);
    states.push(state());
    other.insertBefore(box, b);
    states.push(state());
    a.checked = true;
    states.push(state());
    other.removeChild(box);
    b.checked = true;
    states.push(state());
    form.appendChild(box);
    states.push(state());
    return states;
  });
  // Build a table off-document, as a dialog template does. Keep the live
  // collections across insertions, reparenting and removal.
  observe('table', () => {
    const container = document.createElement('span');
    container.innerHTML = '<table><tfoot><tr></tr></tfoot><tbody></tbody><thead><tr></tr></thead></table>';
    const table = container.firstChild, bodies = table.tBodies, rows = table.rows;
    const body = bodies[0], section = body.rows, row = body.insertRow(-1);
    const cells = row.cells, last = row.insertCell();
    last.innerHTML = '<table><tr><td></td></tr></table>';
    const first = row.insertCell(0);
    first.id = 'first';
    const values = [bodies === table.tBodies, rows === table.rows, rows.length, rows[1] === row,
      row.rowIndex, row.sectionRowIndex, cells.namedItem('first') === first, last.cellIndex];
    const next = table.createTBody();
    next.appendChild(row);
    const inserted = table.insertRow(1);
    values.push(bodies.length, section.length, inserted.parentNode === next, row.sectionRowIndex);
    row.deleteCell(-1);
    table.deleteRow(1);
    next.deleteRow(-1);
    values.push(last.cellIndex, cells.length, row.rowIndex, rows.length);
    return values;
  });
  observe('emptyTable', () => {
    const table = document.createElement('table'), bodies = table.tBodies;
    const row = table.insertRow();
    return [bodies.length, bodies[0] === row.parentNode, table.rows[0] === row];
  });
  observe('cellRange', () => document.createElement('tr').insertCell(1));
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
  // Component libraries keep the list and use Array methods instead of
  // assigning a new list. Read actual style after each adoption change.
  observe('sheets', () => {
    const host = document.body.appendChild(document.createElement('div'));
    const root = host.attachShadow({mode:'open'});
    const item = root.appendChild(document.createElement('div'));
    const display = () => getComputedStyle(item).display;
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(':host{display:block} div{display:flex}');
    const list = root.adoptedStyleSheets;
    const before = [Array.isArray(list), list.push(sheet), display(), list[0] === sheet];
    root.adoptedStyleSheets = [];
    before.push(list === root.adoptedStyleSheets, list.length, display());
    list.unshift(sheet);
    list[1] = sheet;
    before.push(Object.keys(list).join(), Reflect.deleteProperty(list,'0'),
                Reflect.set(list, 'length', 3), display());
    list.splice(0, 1);
    before.push(list.length, list.pop() === sheet, display());
    host.remove();
    return before;
  });
  // Sequence conversion happens before replacing the list. A failure
  // inside the adoption callback leaves the successfully adopted prefix.
  observe('sheetAssignment', () => {
    const list = document.adoptedStyleSheets;
    const first = new CSSStyleSheet(), second = new CSSStyleSheet();
    const style = document.head.appendChild(document.createElement('style'));
    const result = [];
    try {
      list.push(first);
      try { document.adoptedStyleSheets = [second, {}]; }
      catch (e) { result.push(e.name, list.length, list[0] === first); }
      try { document.adoptedStyleSheets = [second, style.sheet]; }
      catch (e) { result.push(e.name, list.length, list[0] === second); }
      try { list[0] = style.sheet; }
      catch (e) { result.push(e.name, list[0] === second); }
      return result;
    } finally {
      document.adoptedStyleSheets = [];
      style.remove();
    }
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
  const {addEventListener: add, removeEventListener: remove, dispatchEvent: fire} = EventTarget.prototype;
  observe('windowListeners', () => {
    const received = [];
    function record(e) { received.push(e.type); }
    add.call(other, 'submit', record);
    other.dispatchEvent(new other.Event('submit'));
    fire.call(other, new Event('submit'));
    remove.call(other, 'submit', record);
    other.dispatchEvent(new other.Event('submit'));
    add.call(null, 'local', record, {once: true});
    fire.call(undefined, new Event('local'));
    return [add === window.addEventListener, received];
  });
  observe('borrowedPerformance', () => {
    const seen = [];
    const child = other.performance;
    Performance.prototype.setResourceTimingBufferSize.call(child, 1000);
    const listener = e => seen.push(e.type);
    add.call(child, 'resourcetimingbufferfull', listener);
    performance.dispatchEvent(new Event('resourcetimingbufferfull'));
    child.dispatchEvent(new other.Event('resourcetimingbufferfull'));
    fire.call(child, new other.Event('resourcetimingbufferfull'));
    remove.call(child, 'resourcetimingbufferfull', listener);
    child.dispatchEvent(new other.Event('resourcetimingbufferfull'));
    return seen;
  });
  observe('invalidTarget', () => add.call(Object.create(Window.prototype), 'submit', () => {}));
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
            "documentNames": [True, True, True, False, True, True, True, 2, True, True, 1,
                              True, True, False, False, True, True, True, True, True, False,
                              "function", 0, True, False],
            "formRadios": [[True, True, True], [False, True, True], [False, False, True],
                           [True, False, True], [True, True, True], [False, True, True]],
            "table": [True, True, 3, True, 1, 0, True, 1, 2, 0, True, 1, -1, 1, -1, 2],
            "emptyTable": [1, True, True], "cellRange": "IndexSizeError",
            "attributes": ["data-a", "data-a", "first", 7, True, "second", True, "third", True, True],
            "sheets": [True, 1, "flex", True, True, 0, "block", "0,1", False, False, "flex", 1, True, "block"],
            "sheetAssignment": ["TypeError", 1, True, "NotAllowedError", 1, True, "NotAllowedError", True],
            "selection": ["B", "A", 0, -1, False],
            "replace": ["/one", 1], "push": ["/two", 2, None],
            "invalid": "TypeError", "crossOrigin": "SecurityError",
            "borrowedPerformance": ["resourcetimingbufferfull", "resourcetimingbufferfull"],
            "windowListeners": [True, ["submit", "submit", "local"]], "invalidTarget": "TypeError",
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
