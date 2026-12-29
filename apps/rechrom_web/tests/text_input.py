"""Check host glyphs, touch and mouse routing, IME edits and caret placement in the Web example."""

import argparse
import os

from playwright.sync_api import sync_playwright

# Only the guest observes its own input. A change in the canvas therefore
# verifies the editor transaction, even when the host also mirrors the value.
GUEST = """<!doctype html><meta charset="utf-8">
<style>
body { margin: 0; background: white }
input { display:block; box-sizing:border-box; padding:5px; font-size:24px;
        width:460px; height:60px; margin:15px 30px; background:#ffffcc }
#pad { height:200px; background:#eee }
#glyphs { display:flex; position:absolute; left:600px; top:20px; font:32px/50px sans-serif }
#glyphs span { display:block; width:60px; text-align:center }
</style>
<div id="glyphs"><span>中</span><span>文</span><span>中</span></div>
<input id="field"><input inputmode="numeric" enterkeyhint="next">
<input type="password" value="secret">
<input inputmode="none" style="position:absolute;left:510px;top:75px;width:200px">
<input virtualkeyboardpolicy="manual" inputmode="tel" style="position:absolute;left:510px;top:150px;width:200px">
<div id="pad"></div>
<script>
const pad = document.getElementById('pad');
let clicks = 0, source = '';
pad.addEventListener('pointerdown', e => { source = e.pointerType; });
pad.addEventListener('click', () => {
  ++clicks;
  if (source === 'touch' && clicks === 1 && navigator.maxTouchPoints > 0)
    pad.style.backgroundColor = '#010203';
  else if (source === 'mouse' && clicks === 2)
    pad.style.backgroundColor = '#040506';
  else pad.style.backgroundColor = 'red';
});
pad.addEventListener('touchstart', e => {
  if (e.touches.length === 2) pad.style.backgroundColor = '#070809';
});
pad.addEventListener('touchcancel', () => { pad.style.backgroundColor = '#0a0b0c'; });
const field = document.getElementById('field');
field.addEventListener('input', () => {
  field.style.backgroundColor = field.value === '中文' ? '#014325' : '#ddd';
});
</script>"""


SECOND = """<!doctype html><body style="background:#174637">
<textarea style="position:absolute;left:30px;top:20px;width:270px;height:80px;font:20px sans-serif">Alpha
Beta</textarea>
<input type="email" style="position:absolute;left:30px;top:120px;width:270px;height:50px">
<script>
document.addEventListener('contextmenu', event => {
  event.preventDefault();
  document.body.style.backgroundColor = '#214263';
});
const oldEditor = document.querySelector('textarea');
let ended = false;
oldEditor.addEventListener('compositionend', () => { ended = true; });
oldEditor.addEventListener('blur', () => {
  if (ended && oldEditor.value === 'replacementni')
    document.body.style.backgroundColor = '#734135';
});
</script>"""


def check_touch_select_all(page, cdp):
    # A touch caret leaves a handle visible. Ctrl+A must dispatch the
    # selection menu and leave the document editable even if it is canceled.
    page.touchscreen.tap(62, 145)
    page.wait_for_function("pageEditor?.value === 'Alpha\\nBeta' && pageEditor.start === pageEditor.end")
    page.keyboard.press("Control+a")
    page.wait_for_function("pageEditor.start === 0 && pageEditor.end === 10")
    page.wait_for_function("color() === '33,66,99'")
    page.keyboard.insert_text("replacement")
    page.wait_for_function("pageEditor.value === 'replacement'")
    # Do not wait for a mirror refresh between the key and text packets.
    # Neither the old caret nor the pre-newline offset may undo the key.
    page.keyboard.press("Control+a")
    page.keyboard.insert_text("第一行")
    page.keyboard.press("Enter")
    page.keyboard.insert_text("second")
    page.wait_for_function("pageEditor.value === '第一行\\nsecond' && editorValue() === pageEditor.value")
    page.keyboard.press("Control+a")
    page.keyboard.insert_text("replacement")
    page.wait_for_function("pageEditor.value === 'replacement'")
    # Move focus with live preedit. The old field must receive compositionend
    # before blur, and the next commit must belong to the email field.
    cdp.send("Input.imeSetComposition", dict(text="ni", selectionStart=2, selectionEnd=2))
    page.wait_for_function("pageEditor.value === 'replacementni'")
    # Restore the viewport just as the keyboard would. The first tap
    # must still hit the page while a resized surface is being embedded.
    for height in (420, 640):
        page.set_viewport_size({"width": 920, "height": height})
        page.wait_for_function(
            "h => canvasHeight() === h * devicePixelRatio", arg=height)
    page.touchscreen.tap(90, 230)
    page.wait_for_function("""pageEditor?.inputType === 'email' &&
                              document.activeElement.inputMode === 'email'""")
    page.keyboard.insert_text("fresh")
    page.wait_for_function("pageEditor.value === 'fresh' && editorValue() === 'fresh'")
    page.wait_for_function("color() === '115,65,53'")


def check_formats(page, cdp):
    # CDP imeSetComposition supplies no spans. Dispatch Blink's TextFormat
    # event on the live context and inspect the guest pixels below the Ws.
    cdp.send("Input.imeSetComposition", dict(text="WWWWWW", selectionStart=6, selectionEnd=6))
    page.wait_for_function("pageEditor.value === 'XWWWWWW' && pageEditor.start === 7")
    page.evaluate("""() => {
      const ctx = document.querySelector('canvas').getContext('2d');
      // Measure the two clause interiors, excluding the caret at the end.
      window.underlineRows = x => {
        const pixels = ctx.getImageData(x, 278, 50, 16).data;
        let rows = 0;
        for (let y = 0; y < 16; ++y) {
          let ink = 0;
          for (let i = 0; i < 50; ++i)
            if (pixels[(y * 50 + i) * 4] < 145) ink++;
          if (ink > 40) rows++;
        }
        return rows;
      };
    }""")
    page.wait_for_function("underlineRows(140) === 2 && underlineRows(272) === 2")
    page.evaluate("""() => {
      const textFormats = [
        new TextFormat({ rangeStart: 1, rangeEnd: 4, underlineStyle: 'solid', underlineThickness: 'thick' }),
        new TextFormat({ rangeStart: 4, rangeEnd: 7, underlineStyle: 'none', underlineThickness: 'none' }),
      ];
      editor().dispatchEvent(new TextFormatUpdateEvent('textformatupdate', { textFormats }));
    }""")
    page.wait_for_function("underlineRows(140) === 4 && underlineRows(272) === 0")


def check_gesture_focus(browser, url):
    # Simulate the native textarea path, including a host with no
    # VirtualKeyboard API. Check focus inside the trusted release handler.
    page = browser.new_page(viewport={"width": 393, "height": 606},
                            device_scale_factor=2, has_touch=True, is_mobile=True)
    page.route("**/welcome.html", lambda route: route.fulfill(
        content_type="text/html", body="""<!doctype html><style>
          input {position:absolute;left:20px;top:50px;width:260px;height:44px;background:#ddffee}
        </style><input type=email enterkeyhint=next>
        <input type=text readonly style="top:150px">"""))
    cdp = page.context.new_cdp_session(page)
    page.add_init_script("""{
      Object.defineProperty(navigator, 'virtualKeyboard', { value: undefined });
      Object.defineProperty(window, 'EditContext', { value: undefined });
      window.hits = [];
      window.Worker = class extends Worker {
        constructor(...args) {
          super(...args);
          this.addEventListener('message', ({ data }) => {
            if (data.type === 'touchEditor') hits.push(data);
            if (data.type === 'text') {
              window.reply = data.state;
              if (reply?.request) window.confirmed = reply.request;
            }
          });
        }
      };
      // A pre-existing native focus (for example from autofocus) alone
      // cannot open the keyboard. Observe the call inside touchend itself.
      let releasing = false;
      const focus = HTMLElement.prototype.focus;
      HTMLElement.prototype.focus = function(...args) {
        if (releasing) window.requestedFocus = this;
        return focus.apply(this, args);
      };
      window.addEventListener('touchend', event => {
        releasing = event.isTrusted;
        window.requestedFocus = null;
      }, true);
      window.addEventListener('touchend', () => {
        releasing = false;
        const el = document.activeElement;
        window.focusAtRelease = [el.nodeName, el.inputMode, el.enterKeyHint, el === requestedFocus];
      });
    }""")
    page.goto(url, wait_until="commit")
    page.wait_for_function("""() => document.querySelector('output')?.hidden &&
      document.querySelector('canvas').getContext('2d').getImageData(320, 310, 1, 1)
        .data.slice(0, 3).join() === '221,255,238'""")
    assert page.evaluate("hits.length === 0")

    def press(x, y, mode, hint):
        # Keep the press and release separate so the input task can run
        # between them, including on a loaded software renderer.
        page.evaluate("window.focusAtRelease = null")
        cdp.send("Input.dispatchTouchEvent", dict(type="touchStart", touchPoints=[dict(x=x, y=y)]))
        page.wait_for_function("hits.length > 0")
        hit = page.evaluate("hits.shift()")
        target = hit["target"]
        assert target["enterKeyHint"] == hint
        assert (target["inputMode"] or target["inputType"]) == mode
        assert not {"value", "start", "end", "x", "y", "width", "height"}.intersection(target)
        cdp.send("Input.dispatchTouchEvent", dict(type="touchEnd", touchPoints=[]))
        assert page.evaluate("focusAtRelease") == ["TEXTAREA", mode, hint, True]
        page.wait_for_function("id => window.confirmed === id", arg=hit["request"])

    # Neither background nor a read-only editor may produce a hit.
    for y in (410, 260):
        page.touchscreen.tap(210, y)
        assert page.evaluate("focusAtRelease[0] !== 'TEXTAREA'")
    press(160, 155, "email", "next")
    page.keyboard.insert_text("user@example.org")
    page.wait_for_function("reply?.value === 'user@example.org'")
    press(230, 63, "search", "go")
    page.wait_for_function("window.reply?.end > reply.start")
    page.keyboard.insert_text("example.org")
    page.wait_for_function("reply?.value === 'example.org' && document.activeElement.value === reply.value")
    page.touchscreen.tap(266, 22)
    # Wait for the new page's icon above the search box, independently
    # of input focus. Opening a tab can also focus the address editor.
    page.wait_for_function("""() => {
      const ctx = document.querySelector('canvas').getContext('2d');
      const pixels = ctx.getImageData(200, 435, 370, 110).data;
      for (let i = 0; i < pixels.length; i += 4)
        if (pixels[i] < 50 && pixels[i+2] > 50) return true;
    }""")
    press(189, 321, "search", "search")
    page.keyboard.insert_text("browser engine")
    page.wait_for_function("reply?.value === 'browser engine' && document.activeElement.value === reply.value")
    page.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url", nargs="?", default="http://127.0.0.1:8080/")
    parser.add_argument("--chromium", default=os.environ.get("CHROMIUM"))
    args = parser.parse_args()
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=args.chromium)
        try:
            page = browser.new_page(viewport={"width": 920, "height": 640},
                                    device_scale_factor=2, has_touch=True, is_mobile=True)
            page.route("**/welcome.html", lambda route: route.fulfill(
                content_type="text/html;charset=utf-8", body=GUEST))
            page.route("**/second.html", lambda route: route.fulfill(
                content_type="text/html", body=SECOND))
            cdp = page.context.new_cdp_session(page)
            cdp.send("Emulation.setTouchEmulationEnabled", dict(enabled=True, maxTouchPoints=5))
            page.add_init_script("""{
              // Desktop touch emulation has no Android IME. Check requests
              // at the native API boundary, including the policy Blink sees.
              const keyboard = navigator.virtualKeyboard;
              const show = keyboard.show;
              window.keyboardRequests = [];
              keyboard.show = function() {
                const el = document.activeElement;
                keyboardRequests.push([el.tagName, el.inputMode, el.virtualKeyboardPolicy]);
                return show.call(this);
              };
              window.editor = () => document.activeElement.editContext || document.activeElement;
              window.editorValue = () => editor().text ?? editor().value;
              // Inspect the Page reply. A correct selection in the host
              // alone would still pass if the bridge sent the end offset.
              window.Worker = class extends Worker {
                constructor(...args) {
                  super(...args);
                  this.addEventListener('message', ({ data }) => {
                    if (data.type === 'text') window.pageEditor = data.state;
                  });
                }
              };
              // The UI worker may be ready long before the first pixels arrive.
              const proto = CanvasRenderingContext2D.prototype;
              const put = proto.putImageData;
              let area = 0;
              proto.putImageData = function(...args) {
                const result = put.apply(this, args);
                if (this.canvas === document.querySelector('canvas')) {
                  window.coveredAtFirstFrame ??= !document.querySelector('output').hidden;
                  // A full frame may arrive as several synchronous strips.
                  if (!area) queueMicrotask(() => {
                    if (area < this.canvas.width * this.canvas.height) window.receivedPatch = true;
                    area = 0;
                  });
                  area += args.length === 7 ? args[5] * args[6] : args[0].width * args[0].height;
                }
                return result;
              };
            }""")
            page.goto(args.url, wait_until="commit")
            page.wait_for_function("document.querySelector('output')?.hidden")
            assert page.evaluate("window.coveredAtFirstFrame"), "Canvas exposed before first frame"
            page.evaluate("""() => {
              const context = document.querySelector('canvas').getContext('2d');
              window.canvasHeight = () => context.canvas.height;
              window.color = (y = 250) => context.getImageData(700, y, 1, 1).data.slice(0, 3).join();
            }""")
            page.wait_for_function("color() === '255,255,204'")
            # Compare ink at the same pixel phase. Repeated missing-glyph
            # boxes and blank text must both fail, regardless of host font.
            page.wait_for_function("""() => {
              const ctx = document.querySelector('canvas').getContext('2d');
              const ink = x => {
                const pixels = ctx.getImageData(x, 210, 120, 100).data;
                const result = [];
                for (let i = 0; i < pixels.length; i += 4)
                  if (pixels[i] < 160) result.push(i);
                return result.join();
              };
              const first = ink(1200), second = ink(1320);
              return first && second && first !== second && first === ink(1440);
            }""")
            page.touchscreen.tap(320, 420)
            page.wait_for_function("color(840) === '1,2,3'")
            page.mouse.click(490, 420)
            page.wait_for_function("color(840) === '4,5,6'")
            cdp.send("Input.dispatchTouchEvent", dict(type="touchStart", touchPoints=[
                dict(x=300, y=410, id=1), dict(x=450, y=410, id=2)]))
            page.wait_for_function("color(840) === '7,8,9'")
            cdp.send("Input.dispatchTouchEvent", dict(type="touchCancel", touchPoints=[]))
            page.wait_for_function("color(840) === '10,11,12'")
            page.touchscreen.tap(145, 135)
            page.wait_for_function("""() => {
              const input = document.activeElement;
              const r = input.getBoundingClientRect();
              return input.inputMode === 'text' && r.x > 29 && r.x < 60 && r.y > 100 && r.y < 150;
            }""")
            # A second tap outside the double-tap interval must reach the IME
            # even with identical editor, text, selection and caret geometry.
            page.wait_for_timeout(350)
            page.touchscreen.tap(145, 135)
            page.wait_for_function("keyboardRequests.length >= 2")
            # A nonzero insertion point distinguishes absolute host positions
            # from preedit offsets. Moving only the selection must also arrive.
            page.keyboard.insert_text("X")
            page.wait_for_function("pageEditor.value === 'X'")
            cdp.send("Input.imeSetComposition", dict(text="a😊b", selectionStart=1, selectionEnd=3))
            page.wait_for_function("""pageEditor.value === 'Xa😊b' &&
                                      pageEditor.start === 2 && pageEditor.end === 4""")
            cdp.send("Input.imeSetComposition", dict(text="a😊b", selectionStart=3, selectionEnd=3))
            page.wait_for_function("pageEditor.start === 4 && pageEditor.end === 4")
            has_context = page.evaluate("typeof EditContext === 'function' && 'editContext' in HTMLElement.prototype")
            control = "DIV" if has_context else "TEXTAREA"
            if has_context:
                check_formats(page, cdp)
            cdp.send("Input.imeSetComposition", dict(text="", selectionStart=0, selectionEnd=0))
            page.wait_for_function("pageEditor.value === 'X' && pageEditor.start === 1")
            page.keyboard.press("Backspace")
            page.wait_for_function("pageEditor.value === ''")
            for text in ["zhong", "zhongwen"]:
                cdp.send("Input.imeSetComposition", dict(
                    text=text, selectionStart=len(text), selectionEnd=len(text)))
            cdp.send("Input.insertText", {"text": "中文"})
            page.wait_for_function("color() === '1,67,37'")
            page.keyboard.press("Backspace")
            page.wait_for_function("editorValue() === '中'")
            page.touchscreen.tap(145, 210)
            page.wait_for_function("""document.activeElement.inputMode === 'numeric' &&
                                      document.activeElement.enterKeyHint === 'next'""")
            page.touchscreen.tap(145, 285)
            page.wait_for_function("""document.activeElement.type === 'password' &&
                                      document.activeElement.value === '••••••'""")
            page.touchscreen.tap(625, 210)
            page.wait_for_function("document.activeElement.inputMode === 'none'")
            page.touchscreen.tap(625, 285)
            page.wait_for_function("document.activeElement.inputMode === 'tel'")
            page.touchscreen.tap(650, 435)
            page.wait_for_function("document.activeElement.tagName === 'CANVAS'")
            # Exercise the same address editor inside an embedded browser.
            # Focus at the document boundary is retargeted to the shadow host.
            page.evaluate("""() => {
              const canvas = document.querySelector('canvas');
              const host = document.createElement('div');
              canvas.replaceWith(host);
              canvas.style.cssText += ';display:block;width:100vw;height:100dvh';
              host.attachShadow({mode: 'open'}).append(canvas);
            }""")
            page.touchscreen.tap(340, 60)
            page.wait_for_function("""() => {
              const input = document.activeElement;
              const r = input.getBoundingClientRect();
              return input.enterKeyHint === 'go' && editor().selectionEnd > editor().selectionStart &&
                     r.x > 120 && r.x < 870 && r.y > 40 && r.y < 85;
            }""")
            # Tap inside the selected address. Mapping its
            # selection rect must stop at the toolbar Page's own viewport.
            page.wait_for_timeout(350)
            page.touchscreen.tap(340, 60)
            page.wait_for_function("keyboardRequests.filter(r => r[1] === 'search').length >= 2")
            page.keyboard.insert_text("中文")
            page.keyboard.press("Backspace")
            page.wait_for_function("editorValue() === '中'")
            page.keyboard.press("Control+a")
            page.wait_for_function("""editor().selectionStart === 0 &&
                                      editor().selectionEnd === 1""")
            assert page.evaluate("window.receivedPatch"), "All edits transferred the full surface"
            address = page.evaluate("location.origin + '/second.html'")
            page.keyboard.insert_text(address)
            page.keyboard.press("Enter")
            page.wait_for_function("color() === '23,70,55'")
            requests = page.evaluate("keyboardRequests")
            assert requests == [
                [control, "text", "manual"],
                [control, "text", "manual"],
                [control, "numeric", "manual"],
                ["INPUT", "text", "manual"],
                [control, "search", "manual"],
                [control, "search", "manual"],
            ], requests
            check_touch_select_all(page, cdp)
            page.close()
            check_gesture_focus(browser, args.url)
            print("Passed first-tap focus, touch select-all, Chinese host glyphs, mouse, touch, multi-touch cancellation, composition, "
                  "keyboard requests, editor changes and address navigation at 2x")
        finally:
            browser.close()


if __name__ == "__main__":
    main()
