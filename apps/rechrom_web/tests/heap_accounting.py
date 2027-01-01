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
                if (url.endsWith('/frame-ready')) {
                    window.frameReady = true;
                    return new Response(null, {status: 204});
                }
                if (url.endsWith('/busy')) {
                    const html = '<!doctype html><title>Busy</title><script src="/block.js"></script>';
                    return new Response(html, {headers: {'content-type': 'text/html'}});
                }
                if (url.endsWith('/block.js')) {
                    window.sentScript = true;
                    return new Response(window.busyScript, {headers: {'content-type': 'text/javascript'}});
                }
                if (url.endsWith('/tile.svg')) {
                    const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">' +
                        '<rect width="100" height="100" fill="#0a5ac8"/></svg>';
                    return {status: 200, headers: [['content-type','image/svg+xml']], body: new Response(svg).body};
                }
                if (url.endsWith('/begin-edits')) {
                    await new Promise(resolve => { window.runEdits = () => resolve(); });
                    return {status: 200, headers: [['content-type','text/plain']], body: new Response('ok').body};
                }
                if (url.includes('/edits-complete/')) {
                    window.edited = new URL(url).pathname;
                    return {status: 200, headers: [['content-type','text/plain']], body: new Response('ok').body};
                }
                const module = url.endsWith('/dependency.js');
                const js = module || url.endsWith('/script.js');
                const body = module ? '/*' + 'x'.repeat(128 * 1024) + '*/ export const ready = true;' :
                    js ? 'window.payload = "' + 'a'.repeat(256 * 1024) + '";' :
                    '<!doctype html><title>Heap fixture</title><!--' + 't'.repeat(32768) + '--><style>p{color:navy}</style>' +
                    '<script src="/script.js"></script><script type="module">import "/dependency.js"</script>' +
                    '<img src="/tile.svg" width="100" height="100">' +
                    '<iframe style="display:none" srcdoc="<body><script>document.body.offsetWidth;' +
                    // Pending transforms retain stream promises in the child's realm.
                    // A controller-to-transform cycle would keep the whole Page alive.
                    `window.transform = new TransformStream();` +
                    `const input = new Blob([new Uint8Array(256)]).stream();` +
                    `window.compressed = new Response(input.pipeThrough(new CompressionStream('gzip'))).arrayBuffer();` +
                    `fetch('https://fixture.test/frame-ready')</script>"></iframe>` +
                    '<a href="#target" style="position:fixed;inset:0;display:block">Link</a>' +
                    '<p id="target">Heap accounting</p><script>' +
                    '(async () => { const el = document.getElementById("target");' +
                    'if (document.styleSheets[0].cssRules[0].selectorText !== "p") throw Error("CSS rule");' +
                    'const box = document.createElement("div"); box.hidden = true; document.body.appendChild(box);' +
                    'box.textContent = "held"; const held = box.firstChild; box.textContent = "held";' +
                    'if (box.firstChild !== held) throw new Error("identical unobserved text");' +
                    'box.textContent = "record";' +
                    'const watcher = new MutationObserver(() => {}); watcher.observe(box, {childList:true});' +
                    'box.textContent = "record"; const records = watcher.takeRecords(); watcher.disconnect();' +
                    'const active = box.firstChild; box.textContent = "record";' +
                    'if (records.length !== 1 || records[0].addedNodes[0] !== active || box.firstChild === active)' +
                    '  throw new Error("child-list replacement");' +
                    'const walker = document.createTreeWalker(box); walker.nextNode();' +
                    'box.textContent = "static"; const snapshot = new StaticRange({' +
                    '  startContainer:box.firstChild, startOffset:0, endContainer:box.firstChild, endOffset:1});' +
                    'box.textContent = "iterator"; const iterator = document.createNodeIterator(box.firstChild);' +
                    'const record = await new Promise(resolve => {' +
                    '  const observer = new MutationObserver(records => resolve(records[0]));' +
                    '  observer.observe(el, {attributes: true}); el.setAttribute("data-ready", "yes");' +
                    '}); window.keptRecord = record;' +
                    'const channel = window.channel = new MessageChannel();' +
                    'const value = await new Promise(resolve => {' +
                    '  channel.port1.onmessage = event => resolve(event.data);' +
                    '  channel.port2.postMessage(record.target.getAttribute("data-ready"));' +
                    '}); if (value !== "yes") throw new Error("message delivery");' +
                    'await fetch("/begin-edits");' +
                    'document.title = "Edited fixture";' +
                    'const text = el.firstChild;' +
                    'for (let i = 0; i < 256; ++i) text.replaceData(0, text.length, "a".repeat(4092) + String(1000+i));' +
                    // Transient registrations hold removed descendants until
                    // delivery even when the observer receives no records.
                    'watcher.observe(box, {subtree:true, attributes:true});' +
                    'for (let i = 0; i < 32; ++i) box.textContent = "t".repeat(4092) + String(1000+i);' +
                    'await Promise.resolve(); watcher.disconnect();' +
                    'for (let i = 32; i < 248; ++i) box.textContent = "b".repeat(4092) + String(1000+i);' +
                    // Force a LayoutObject for the last replacements. The
                    // old Text can outlive its wrapper until layout detaches.
                    'box.hidden = false; box.style.cssText = "width:80px;white-space:nowrap;overflow:hidden";' +
                    'for (let i = 248; i < 256; ++i) {' +
                    '  box.textContent = "b".repeat(4092) + String(1000+i); void box.offsetWidth;' +
                    '}' +
                    'const removed = records[0].removedNodes[0];' +
                    'if (held.parentNode || held.data !== "held" || removed === active || removed.data !== "record" ||' +
                    '    walker.currentNode.data !== "record" || snapshot.startContainer.data !== "static" ||' +
                    '    iterator.root.data !== "iterator" || box.childNodes.length !== 1)' +
                    '  throw new Error("retained Text lost");' +
                    'box.appendChild(held); box.appendChild(removed);' +
                    'if (box.lastChild !== removed || !box.textContent.endsWith("1255heldrecord"))' +
                    '  throw new Error("reinserted text");' +
                    'let remaining = 4096; channel.port1.onmessage = () => {' +
                    '  if (--remaining > 0) channel.port2.postMessage(1);' +
                    '}; channel.port2.postMessage(1);' +
                    'await fetch("/edits-complete/" + text.length + "/" + text.data.slice(-4));' +
                    '})();</script>';
                return {status:200, headers:[['content-type', js ? 'text/javascript' : 'text/html']],
                    body:new Response(body).body};
            }}
        });
        canvas.focus();
        window.sample = async () => {
            const stats = await app.memoryStats();
            const {heap, instance, wasiHeap, ledger, linearBytes} = stats;
            const ids = new Set();
            function sum(node) {
                if (node.id !== undefined) {
                    if (ids.has(node.id)) throw new Error('Duplicate allocator ' + node.id);
                    ids.add(node.id);
                }
                if (!node.children) return node.bytes;
                const total = node.children.reduce((n, c) => n + sum(c), 0);
                if ('bytes' in node || total !== node.totalBytes) throw new Error(node.name);
                return total;
            }
            if (!ledger || sum(ledger) !== linearBytes) throw new Error(stats.status);
            const wasi = ledger.children.find(c => c.name === 'WASI');
            const rust = wasi.children.find(c => c.name === 'Rust');
            const browser = rust.children.find(c => c.name === 'Browser');
            const other = rust.children.find(c => c.name === 'UnattributedRust');
            if (other.source !== 'host' || other.bytes !== heap.otherBytes ||
                other.bytes + instance.liveBytes !== heap.liveBytes) throw new Error('Host capture');
            if (wasi.totalBytes !== wasiHeap.usableBytes || rust.totalBytes !== heap.liveBytes ||
                browser.totalBytes !== instance.liveBytes) throw new Error('Unexpected memory totals');
            // Multiple renderer sequences can own identically named
            // arenas. Only count direct children, excluding Page workers.
            const bytes = name => browser.children.filter(c => c.name === name)
                .reduce((total, c) => total + (c.bytes ?? c.totalBytes), 0);
            const owned = (node, name) => node.name === name ? node.bytes ?? node.totalBytes :
                (node.children ?? []).reduce((total, child) => total + owned(child, name), 0);
            const owners = browser.children.filter(c => c.name === 'Page').map(p => ({
                id: p.id, title: p.title, dom: owned(p, 'DOM'), text: owned(p, 'CharacterData'),
                body: owned(p, 'ResponseBody'),
                source: owned(p, 'SourceMetadata'), rules: owned(p, 'ParsedRules'),
                strings: owned(p, 'BlinkString'), projection: owned(p, 'CSSOM'),
                fragments: owned(p, 'FragmentPaint'), bindings: owned(p, 'HostFunctions'),
                objects: owned(p, 'ObjectTree'), prePaint: owned(p, 'PrePaint'),
                html: owned(p, 'HTMLParser'), modules: owned(p, 'ModuleLoader'),
                graph: owned(p, 'HostGraph'), domBindings: owned(p, 'Bindings'), paint: owned(p, 'Paint'),
                attrs: owned(p, 'Attributes'), styles: owned(p, 'ResolvedStyle'),
                updates: owned(p, 'StyleUpdates'), selectors: owned(p, 'SelectorCache'),
                matches: owned(p, 'MatchedProperties'),
                events: owned(p, 'EventLoop'), script: owned(p, 'QuickJS'),
            }));
            return { owners, rust: heap.liveBytes, scoped: instance.liveBytes, pages: browser.children.filter(c => c.name === 'Page').map(c => c.id),
                cache: bytes('CodeCache'), arena: bytes('LayoutHeap'), canvas: bytes('Canvas'),
                callFrames: bytes('QuickJSCallFrames'), webIDL: bytes('WebIDL'),
                registry: bytes('WebIDLRegistry'),
                ua: bytes('UserAgentStyleSheets'), atoms: bytes('AtomicStrings'),
                wasiHeap };
        };
        window.poll = setInterval(async () => { window.last = await sample(); }, 100);
    }""")
    try:
        page.wait_for_function("""() => document.title.endsWith('about:blank') &&
            window.last?.canvas > 0 && last.pages.length === 2 && last.wasiHeap.skiaNetUsableBytes > 0 &&
            last.owners.some(p => p.script > 0) && last.owners.every(p => p.fragments > 0)""")
        before = page.evaluate("sample()")
        assert {p["title"] for p in before["owners"]} == {"Browser controls", "Blank page"}
        page.keyboard.press("Control+t")
        page.wait_for_function("document.title.endsWith('about:home')")
        page.evaluate("app.navigate('https://fixture.test/')")
        page.wait_for_function("""ids => last.cache > 0 && last.pages.length === 3 &&
            last.owners.some(p => !ids.includes(p.id) && p.text >= 32768 * 3 &&
                p.body >= 262144 && p.source >= 262144 &&
                p.rules > 0 && p.strings > 0 &&
                p.objects > 0 && p.prePaint > 0 && p.fragments > 0 &&
                p.bindings > 0 && p.html >= 32768 && p.modules >= 131072 &&
                p.graph > 0 && p.domBindings > 0 && p.paint > 0 && p.attrs > 0 && p.styles > 0 && p.updates > 0 &&
                p.selectors > 0 && p.matches > 0 && p.events > 0)""", arg=before["pages"])
        # A retained mutation record and its target have crossed the observer
        # callback, and a MessagePort delivered the attribute value.
        page.wait_for_function("typeof window.runEdits === 'function'")
        # A child realm retaining its own executor keeps every context on
        # the shared QuickJS heap alive. Require a real child script turn
        # before checking that the Page disappears on close.
        page.wait_for_function("window.frameReady === true")
        # An external SVG must reach compositor playback before closing. A
        # thread-local record cache used to retain the closed Page's CompositorPaint.
        page.wait_for_function("""() => document.querySelector('canvas').getContext('2d')
            .getImageData(40, 130, 1, 1).data.join() === '10,90,200,255'""")
        loaded = page.evaluate("sample()")
        content, = [p for p in loaded["owners"] if p["id"] not in before["pages"]]
        assert content["title"] == "Heap fixture", content
        # CSSStyleSheet::item reads a single typed rule. Its parsed sheet
        # stays charged to ParsedRules without serializing a CSSOM array.
        assert content["rules"] > 0 and content["projection"] == 0, content
        # Anchor default actions cache their target and document. A sanitizer
        # owned by the document must not keep those actions alive on close.
        page.mouse.move(320, 250)
        page.mouse.wheel(0, 240)
        page.evaluate("runEdits()")
        page.wait_for_function("window.edited !== undefined")
        assert page.evaluate("window.edited") == "/edits-complete/4096/1255"
        page.wait_for_function("""id => last.owners.some(p =>
            p.id === id && p.title === 'Edited fixture')""", arg=content["id"])
        edited = page.evaluate("sample()")
        current, = [p for p in edited["owners"] if p["id"] == content["id"]]
        # Both the in-place edit and the replacement retain the current
        # 4096-unit text. Also bound DOM growth to catch empty arena slots
        # accumulating even if the old strings themselves were released.
        assert 0 < current["text"] - content["text"] < 64 * 1024, (content, current)
        assert current["dom"] - content["dom"] < 128 * 1024, (content, current)
        # Close during a bounded message chain. Each delivery schedules only
        # one more task, keeping the port busy without growing its queue.
        page.locator("canvas").focus()
        page.keyboard.press("Control+w")
        page.wait_for_function("""ids => {
            const s = last;
            return document.title.endsWith('about:blank') && String(ids) === String(s.pages);
        }""", arg=before["pages"])
        after = page.evaluate("sample()")
        assert before["cache"] == 0 and after["cache"] > 0, (before["cache"], after["cache"])
        assert after["arena"] > 0
        # Per-document indexes over shared UA sheets must disappear with their Page.
        assert loaded["ua"] == after["ua"] > 0
        assert loaded["webIDL"] == after["webIDL"] > 0
        assert loaded["registry"] == after["registry"] > 0
        assert loaded["callFrames"] == after["callFrames"] >= 1024 * 1024
        for view in (before, loaded, after):
            assert view["atoms"] > 0, view
            wasi = view["wasiHeap"]
            assert wasi["usableBytes"] >= view["rust"] >= view["scoped"] > 0
            assert 0 < wasi["skiaNetUsableBytes"] < wasi["usableBytes"], view
        # Closing the content document must also release obsolete fragments
        # in the long-lived, scriptless controls document. Allow the cost of
        # one additional visible tab for warm-up and asynchronous collection.
        controls, = [p for p in before["owners"] if not p["script"]]
        assert controls["fragments"] > 0
        for lap in range(8):
            page.locator("canvas").focus()
            page.keyboard.press("Control+t")
            page.wait_for_function("document.title.endsWith('about:home')")
            page.evaluate("app.navigate('about:blank')")
            page.wait_for_function("""() => document.title.endsWith('about:blank') &&
                last.pages.length === 3 && last.owners.filter(p => p.script > 0).length === 2""")
            if lap == 0:
                mounted, = [p for p in page.evaluate("sample()")["owners"] if p["id"] == controls["id"]]
            page.keyboard.press("Control+w")
            page.wait_for_function("ids => String(ids) === String(last.pages)", arg=before["pages"])
        page.wait_for_function("""mounted => {
            const p = last.owners.find(p => p.id === mounted.id);
            return p && p.fragments > 0 && p.fragments <= mounted.fragments;
        }""", arg=mounted)
        # A Stop task cannot run behind an infinite script or an unbounded
        # checkpoint. Both must release the Page on the shared renderer and
        # allow the next tab to execute on that same thread.
        for script in ("for (;;) {}", "function again(){Promise.resolve().then(again)} again()"):
            page.locator("canvas").focus()
            page.keyboard.press("Control+t")
            page.wait_for_function("document.title.endsWith('about:home')")
            page.evaluate("""script => {
                window.sentScript = false;
                window.busyScript = script;
                app.navigate('https://fixture.test/busy');
            }""", script)
            page.wait_for_function("sentScript && last.pages.length === 3")
            # Give the external script a turn to enter the loop.
            page.wait_for_timeout(500)
            page.keyboard.press("Control+w")
            page.wait_for_function("ids => String(ids) === String(last.pages)", arg=before["pages"])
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
