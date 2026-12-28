// The Page paints the field. A transparent native text client at its caret
// lets the host position the IME candidate window and present a soft keyboard.
export function createTextInput({ canvas, signal, compose, commit, replace, enter }) {
  const doc = canvas.ownerDocument;
  let active, caret, composing = false, value = '', touchDown = false;
  function makeElement(password) {
    const el = doc.createElement(password ? 'input' : 'textarea');
    if (password) el.type = 'password';
    else el.wrap = 'off';
    el.tabIndex = -1;
    el.hidden = true;
    el.autocomplete = 'off';
    el.autocapitalize = 'off';
    el.spellcheck = false;
    el.setAttribute('autocorrect', 'off');
    el.setAttribute('aria-label', 'Rechrom');
    el.style.cssText = 'position:fixed;left:0;top:0;width:1px;height:1em;font-size:16px;' +
      'border:0;padding:0;margin:0;opacity:0;pointer-events:none;overflow:hidden;resize:none';
    const on = (type, fn) => el.addEventListener(type, event => {
      if (el === active) fn(event);
    }, { signal });
    on('compositionstart', () => { composing = true; });
    on('compositionupdate', e => { if (composing) compose(e.data); });
    on('compositionend', e => {
      if (!composing) return;
      composing = false;
      value = el.value;
      if (e.data) commit(e.data);
      else compose('');
    });
    on('beforeinput', e => {
      if (composing || e.isComposing) return;
      if (e.inputType === 'insertParagraph' || e.inputType === 'insertLineBreak') {
        e.preventDefault();
        enter();
      }
    });
    on('input', e => {
      if (composing || e.isComposing || e.inputType === 'insertFromComposition') return;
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
      if (next !== value) replace(start, end, next.slice(start, tail));
      value = next;
    });
    doc.body.append(el);
    return el;
  }
  const text = makeElement(false), password = makeElement(true);
  const elements = [text, password];
  signal.addEventListener('abort', () => {
    active = null;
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
  }
  const view = doc.defaultView;
  view.addEventListener('scroll', position, { capture: true, signal });
  view.addEventListener('resize', position, { signal });
  function activate() {
    if (!active || doc.activeElement !== canvas) return;
    position();
    active.focus({ preventScroll: true });
  }
  // When the worker answers between touch down and up, focus from the
  // user gesture itself. Never focus an editor just because a page loaded.
  canvas.addEventListener('pointerdown', e => {
    if (e.isPrimary) touchDown = e.pointerType === 'touch';
  }, { signal });
  for (const type of ['pointerup', 'pointercancel']) canvas.addEventListener(type, e => {
    if (e.isPrimary) touchDown = false;
  }, { signal });
  canvas.addEventListener('click', activate, { signal });
  function updateState(state) {
    if (!state) {
      const old = active;
      active = null;
      composing = false;
      value = '';
      if (old && doc.activeElement === old) canvas.focus({ preventScroll: true });
      if (old) { old.value = ''; old.hidden = true; }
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
    if (!composing) {
      value = state.value;
      if (el.value !== value) el.value = value;
      if (el.selectionStart !== state.start || el.selectionEnd !== state.end)
        el.setSelectionRange(state.start, state.end);
    }
    if (!touchDown) activate();
  }
  return { elements, updateState, activate };
}
