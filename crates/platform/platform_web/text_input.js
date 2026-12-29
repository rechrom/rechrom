// The Page paints the field. A transparent native text client at its caret
// lets the host position the IME candidate window and present a soft keyboard.
export function createTextInput({ canvas, signal, compose, commit, replace, enter }) {
  const doc = canvas.ownerDocument;
  const view = doc.defaultView;
  const keyboard = view.navigator.virtualKeyboard;
  let active, caret, composition, value = '';
  let selectionStart, selectionEnd;
  function rememberSelection(editor) {
    selectionStart = editor.selectionStart;
    selectionEnd = editor.selectionEnd;
  }
  function edit(editor, start, end, text) {
    // Key events and IME commands share the Page queue. A preceding key
    // may have moved the selection before its state reaches this mirror.
    // Commit normal typing at the Page selection (input_method_controller.cc:
    // 694-717, 934-964). Keep explicit ranges for surrounding-text edits.
    const atSelection = start === selectionStart && end === selectionEnd;
    rememberSelection(editor);
    if (text && atSelection) commit(text);
    else replace(start, end, text);
  }

  function makeElement(password) {
    // Only EditContext exposes the IME's text formats. Passwords always
    // use a secure native control and never enter an EditContext.
    const context = !password && typeof view.EditContext === 'function' &&
      'editContext' in view.HTMLElement.prototype ? new view.EditContext() : null;
    const el = doc.createElement(password ? 'input' : context ? 'div' : 'textarea');
    if (password) el.type = 'password';
    else if (context) {
      el.contentEditable = 'plaintext-only';
      el.editContext = context;
    } else el.wrap = 'off';
    el.tabIndex = -1;
    el.hidden = true;
    // Keep native IME focus separate from a widget request to show the
    // keyboard (Blink input_method_controller.cc:1961-1969).
    if (typeof keyboard?.show === 'function' && 'virtualKeyboardPolicy' in el)
      el.virtualKeyboardPolicy = 'manual';
    el.autocomplete = 'off';
    el.autocapitalize = 'off';
    el.spellcheck = false;
    el.setAttribute('autocorrect', 'off');
    el.setAttribute('aria-label', 'Rechrom');
    el.style.cssText = 'position:fixed;left:0;top:0;width:1px;height:1em;font-size:16px;' +
      'border:0;padding:0;margin:0;opacity:0;pointer-events:none;overflow:hidden;resize:none';
    const on = (type, fn, target = el) => target.addEventListener(type, event => {
      if (el === active) fn(event);
    }, { signal });
    // A native commit can emit a final text update and compositionend
    // in one task (edit_context.cc:675-719). Only publish the latter in
    // that case. A subsequent preedit must never overtake the pending one.
    function sendPreedit() {
      if (!composition?.text || composition.sent) return;
      const { text, start, end, formats } = composition;
      composition.sent = true;
      compose(text, start, end, formats);
    }
    function stagePreedit(update) {
      sendPreedit();
      composition = update;
      view.setTimeout(() => {
        if (el !== active || composition !== update || update.sent) return;
        if (!context) readSelection();
        sendPreedit();
      }, 0);
    }
    // The control still has the *old* selection during compositionupdate.
    // Read the new one after insertion, including caret-only changes.
    function readSelection() {
      if (!composition?.text) return;
      const { offset, text } = composition;
      const start = el.selectionStart - offset, end = el.selectionEnd - offset;
      if (start < 0 || end > text.length || el.value.slice(offset, offset + text.length) !== text)
        return;
      if (composition.start === start && composition.end === end) return;
      composition.start = start;
      composition.end = end;
      composition.sent = false;
      return true;
    }
    on('compositionstart', () => {
      composition = { offset: (context || el).selectionStart };
    }, context || el);
    on('compositionend', e => {
      if (!composition) return;
      composition = null;
      rememberSelection(context || el);
      if (!context) value = el.value;
      if (e.data) commit(e.data);
      else compose('', 0, 0);
    }, context || el);
    on('beforeinput', e => {
      if (composition || e.isComposing) return;
      if (e.inputType === 'insertParagraph' || e.inputType === 'insertLineBreak') {
        e.preventDefault();
        enter();
      }
    });
    if (context) {
      // Blink core/editing/ime/edit_context.cc:138-190,460-481. Each
      // preedit textupdate is followed by its formats, including an empty
      // list. Send one SetComposition with both, relative to the new text.
      on('textupdate', e => {
        if (!composition) {
          edit(context, e.updateRangeStart, e.updateRangeEnd, e.text);
          return;
        }
        stagePreedit({ offset: e.updateRangeStart, text: e.text,
          start: e.selectionStart - e.updateRangeStart, end: e.selectionEnd - e.updateRangeStart });
      }, context);
      on('textformatupdate', e => {
        if (!composition?.text) return;
        const { offset } = composition;
        composition.formats = e.getTextFormats().map(f => ({
          rangeStart: f.rangeStart - offset, rangeEnd: f.rangeEnd - offset,
          underlineStyle: f.underlineStyle, underlineThickness: f.underlineThickness,
        }));
        if (composition.sent) stagePreedit({ ...composition, sent: false });
        if (composition.formats.length) sendPreedit();
      }, context);
      // SetComposition requests bounds after its (possibly empty) formats.
      // CommitText instead ends composition and clears the pending update.
      on('characterboundsupdate', sendPreedit, context);
      on('paste', e => {
        if (composition || !e.clipboardData) return;
        e.preventDefault();
        const text = e.clipboardData.getData('text/plain');
        if (text) commit(text);
      });
    } else {
      on('compositionupdate', e => {
        if (composition) stagePreedit({ offset: composition.offset, text: e.data });
      });
      on('selectionchange', () => {
        if (readSelection()) sendPreedit();
      });
      on('input', e => {
        if (composition) return readSelection();
        if (e.isComposing || e.inputType === 'insertFromComposition') return;
        const next = el.value;
        // Native keyboards may replace a surrounding range without a keydown.
        // Anchor the difference at the new caret to disambiguate repeated text.
        let start = 0, end = value.length, tail = next.length;
        while (end && tail > el.selectionEnd && value[end - 1] === next[tail - 1]) {
          end--;
          tail--;
        }
        while (start < end && start < tail && value[start] === next[start]) start++;
        if (start > 0 && /[\uD800-\uDBFF]/.test(value[start - 1])) start--;
        if (next !== value) edit(el, start, end, next.slice(start, tail));
        value = next;
      });
    }
    doc.body.append(el);
    return el;
  }
  const text = makeElement(false), password = makeElement(true);
  const elements = [text, password];
  signal.addEventListener('abort', () => {
    active = null;
    composition = null;
    for (const el of elements) el.remove();
  }, { once: true });

  function position() {
    if (!active || !caret?.height || !canvas.clientWidth || !canvas.clientHeight) return;
    const rect = canvas.getBoundingClientRect();
    const sx = rect.width / canvas.clientWidth, sy = rect.height / canvas.clientHeight;
    const height = Math.max(1, caret.height * sy);
    const x = Math.max(0, Math.min(rect.width - 1, caret.x * sx));
    const y = Math.max(0, Math.min(rect.height - height, caret.y * sy));
    active.style.left = rect.left + x + 'px';
    active.style.top = rect.top + y + 'px';
    active.style.height = active.style.lineHeight = height + 'px';
    if (active.editContext) {
      active.editContext.updateControlBounds(rect);
      active.editContext.updateSelectionBounds(
        new view.DOMRect(rect.left + x, rect.top + y, Math.max(1, caret.width * sx), height));
    }
  }
  view.addEventListener('scroll', position, { capture: true, signal });
  view.addEventListener('resize', position, { signal });
  // WebKit on iOS may receive the worker's keyboard request after the
  // initiating gesture. A repeat tap can refocus synchronously without
  // blurring the editor or resetting its IME. A prevented pointerdown
  // can suppress the compatibility click, so use touchend.
  let touch, requested;
  if (typeof keyboard?.show !== 'function') {
    canvas.addEventListener('touchend', e => {
      const previous = requested;
      requested = null;
      touch = null;
      if (!e.isTrusted || e.touches.length || e.changedTouches.length !== 1) return;
      const { clientX: x, clientY: y } = e.changedTouches[0];
      touch = { x, y };
      if (!previous || previous.editor !== active || composition || doc.activeElement !== active) return;
      if (Math.hypot(x - previous.x, y - previous.y) <= active.getBoundingClientRect().height)
        active.focus({ preventScroll: true });
    }, { signal, passive: true });
  }
  function activate() {
    if (!active || active.inputMode === 'none') return;
    // An explicit widget request does not require the canvas to own focus.
    active.focus({ preventScroll: true });
    if (doc.activeElement === active && active.virtualKeyboardPolicy === 'manual')
      keyboard.show();
    else if (touch) requested = { ...touch, editor: active };
  }
  function updateState(state) {
    if (!state) {
      requested = null;
      const old = active;
      active = null;
      composition = null;
      value = '';
      if (old && doc.activeElement === old) canvas.focus({ preventScroll: true });
      if (old) {
        if (old.editContext) old.editContext.updateText(0, old.editContext.text.length, '');
        else old.value = '';
        old.hidden = true;
      }
      return;
    }
    const { inputType, inputMode, enterKeyHint } = state;
    caret = state.caret;
    const el = inputType === 'password' ? password : text;
    active = el;
    el.hidden = false;
    const fallback = { number: 'decimal', password: 'text', textarea: 'text' };
    el.inputMode = inputMode || fallback[inputType] || inputType;
    el.enterKeyHint = enterKeyHint || (inputType === 'search' ? 'search' : inputType === 'url' ? 'go' : 'enter');
    position();
    if (!composition) {
      const context = el.editContext;
      if (context) {
        if (context.text !== state.value) context.updateText(0, context.text.length, state.value);
        if (context.selectionStart !== state.start || context.selectionEnd !== state.end)
          context.updateSelection(state.start, state.end);
      } else {
        value = state.value;
        if (el.value !== value) el.value = value;
        if (el.selectionStart !== state.start || el.selectionEnd !== state.end)
          el.setSelectionRange(state.start, state.end);
      }
      rememberSelection(context || el);
    }
    // Passive updates must not take focus from other controls in the host.
    // Inside a shadow tree the document sees the host, not the canvas.
    if (canvas.getRootNode().activeElement === canvas) el.focus({ preventScroll: true });
  }
  return { elements, updateState, activate };
}
