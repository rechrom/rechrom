#!/usr/bin/env node
// Interaction-correctness harness: replays the same user-input scenarios in
// headless Rechrom (HTTP DevTools transport) and headless Microsoft Edge (CDP
// over WebSocket), then compares the EFFECTS of each step: DOM-visible state
// (focus, selection, scroll, form values, :hover/:active, open
// details/dialog/popover), the trusted event sequence a page observes, and
// the viewport pixels (union RGBA mask, as tools/pixel_diff.py).
//
// Zero dependencies: Node >= 22 (global fetch and WebSocket, zlib).
//
//   node tools/interaction_compare.mjs --rechrom <rechrom.exe> \
//     --scenarios tools/interaction_fixtures/scenarios.json --out <dir> \
//     [--only id[,id]] [--width 1280 --height 720] [--edge <msedge.exe>] \
//     [--self-check [edge|rechrom]]
//
// --self-check runs the same browser twice (default Edge) and compares the
// two runs; a reliable harness reports zero state and event differences.
//
// Scenario file: [{ "id", "url" (relative to the scenario file), "steps": [
//   { "do": "move"|"hover", target },
//   { "do": "click", target, "count"?: 1|2|3, "button"?: "left"|"right" },
//   { "do": "down"|"up", target }                 mouse press / release only
//   { "do": "drag", "from": target, "to": target, "n"?: 8 },
//   { "do": "wheel", target, "dx"?: 0, "dy": 100 },
//   { "do": "key", "key": "Tab"|"Shift+Tab"|"Enter"|"a"|..., "repeat"?: 1 },
//   { "do": "type", "text": "abc" },              Input.insertText
//   { "do": "tab", "n": 3, "shift"?: false },
//   { "do": "wait", "ms": 300 } ], "name"? per step }]
// A target is {"x","y"} (CSS px in the viewport) or {"sel", "frame"?,
// "char"?, "at"?: [fx, fy], "offset"?: [dx, dy]}: the selector is resolved in
// EACH browser separately (layouts may differ), to the element's border box,
// or with "char" to the rect of that character offset in the element's text;
// "frame" is a selector for a same-origin iframe that contains it.

import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import { spawn } from "node:child_process";
import { pathToFileURL } from "node:url";

// ---------------------------------------------------------------- CLI

function parseArgs(argv) {
  const args = {
    width: 1280, height: 720, only: null, selfCheck: null,
    edge: "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const next = () => argv[++i];
    if (a === "--rechrom") args.rechrom = next();
    else if (a === "--edge") args.edge = next();
    else if (a === "--scenarios") args.scenarios = next();
    else if (a === "--out") args.out = next();
    else if (a === "--only") args.only = next().split(",");
    else if (a === "--width") args.width = Number(next());
    else if (a === "--height") args.height = Number(next());
    else if (a === "--self-check") {
      args.selfCheck = argv[i + 1] && !argv[i + 1].startsWith("--") ? next() : "edge";
    } else throw new Error(`unknown argument ${a}`);
  }
  if (!args.scenarios || !args.out) {
    throw new Error("usage: interaction_compare.mjs --rechrom EXE --scenarios FILE --out DIR [--only id] [--width W --height H] [--self-check [edge|rechrom]]");
  }
  if (!args.selfCheck && !args.rechrom) throw new Error("--rechrom is required");
  if (args.selfCheck === "rechrom" && !args.rechrom) throw new Error("--rechrom is required");
  return args;
}

const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

// ---------------------------------------------------------------- page-side JS

// Installed into every same-origin frame. Logs trusted-or-not events into the
// top window's __icLog; high-frequency or coalesced events (scroll,
// selectionchange, wheel) go to an unordered per-step set instead, because
// their count and interleaving depend on frame timing, not on behaviour.
const PAGE_LIB = String.raw`
(function () {
  const top = window;
  if (top.__ic) return;
  const ORDERED = ["pointerover", "pointerout", "pointerdown", "pointerup",
    "mousedown", "mouseup", "click", "dblclick", "auxclick", "contextmenu",
    "focusin", "focusout", "beforeinput", "input", "change", "keydown", "keyup",
    "submit", "reset", "invalid", "toggle", "beforetoggle", "close", "cancel"];
  const UNORDERED = ["scroll", "selectionchange", "wheel"];
  // Frames are found top-down from the iframe elements by document identity;
  // window.parent / frameElement are themselves under test, so they are
  // probed (frameLinks) but never relied on.
  function childFrames(doc) {
    const out = [];
    for (const f of doc.querySelectorAll("iframe,frame")) {
      try { if (f.contentDocument) out.push(f); } catch (_) {}
    }
    return out;
  }
  function docPrefix(doc, from, prefix) {
    from = from || top.document;
    prefix = prefix || "";
    if (doc === from) return prefix;
    for (const f of childFrames(from)) {
      const found = docPrefix(doc, f.contentDocument, prefix + elementPath(f) + "|");
      if (found !== null) return found;
    }
    return from === top.document ? "?|" : null;
  }
  function framePrefix(win) {
    try { return docPrefix(win.document); } catch (_) { return "?|"; }
  }
  function elementPath(n) {
    const parts = [];
    let e = n;
    while (e && e.nodeType === 1) {
      let s = e.localName;
      if (e.id) { parts.unshift(s + "#" + e.id); break; }
      if (e.classList && e.classList.length) s += "." + Array.from(e.classList).join(".");
      const p = e.parentElement;
      if (p && s !== "html" && s !== "body") s += ":nth-child(" + (Array.prototype.indexOf.call(p.children, e) + 1) + ")";
      parts.unshift(s);
      e = e.parentElement;
    }
    return parts.join(">");
  }
  function path(n) {
    if (n == null) return null;
    if (n.window === n) return framePrefix(n) + "window";
    if (n.nodeType === 9) return docPrefix(n) + "#document";
    const pre = n.ownerDocument ? docPrefix(n.ownerDocument) : "";
    if (n.nodeType === 3) {
      const parent = n.parentNode;
      if (!parent) return pre + "#detached-text";
      return path(parent) + "/#text" + Array.prototype.indexOf.call(parent.childNodes, n);
    }
    if (n.nodeType === 11) return pre + (n.host ? elementPath(n.host) + "/#shadow" : "#fragment");
    if (n.nodeType !== 1) return pre + "#node" + n.nodeType;
    return pre + elementPath(n);
  }
  const log = [];
  const unordered = {};
  function record(e) {
    const entry = { type: e.type, target: path(e.target), trusted: e.isTrusted };
    if (e.type.startsWith("key")) { entry.key = e.key; entry.code = e.code; }
    if (e.type.startsWith("mouse") || e.type.startsWith("pointer") || e.type.endsWith("click") || e.type === "contextmenu") {
      entry.button = e.button;
      if (e.type.endsWith("click") || e.type === "mousedown" || e.type === "mouseup") entry.detail = e.detail;
    }
    if (e.type === "input" || e.type === "beforeinput") { entry.inputType = e.inputType; entry.data = e.data; }
    if (e.type === "focusin" || e.type === "focusout") entry.related = path(e.relatedTarget);
    if (e.type === "toggle" || e.type === "beforetoggle") { entry.oldState = e.oldState; entry.newState = e.newState; }
    if (e.type === "submit") entry.submitter = path(e.submitter);
    log.push(entry);
  }
  function recordUnordered(e) {
    const key = e.type + "@" + path(e.target);
    unordered[key] = (unordered[key] || 0) + 1;
  }
  function install(win) {
    let installed = false;
    try {
      if (!win.__icInstalled) {
        win.__icInstalled = true;
        installed = true;
        if (win === top) {
          for (const t of ORDERED) win.addEventListener(t, record, true);
          for (const t of UNORDERED) win.addEventListener(t, recordUnordered, { capture: true, passive: true });
        } else {
          // Child-frame listeners are added by a script element in the child
          // document, so they belong to the child's realm as a page script's
          // would; they forward to the top recorder through a window property.
          win.__icSink = record;
          win.__icSinkUnordered = recordUnordered;
          const doc = win.document;
          const s = doc.createElement("script");
          s.textContent = "(function(){var O=" + JSON.stringify(ORDERED) + ",U=" + JSON.stringify(UNORDERED) +
            ";O.forEach(function(t){addEventListener(t,function(e){window.__icSink(e);},true);});" +
            "U.forEach(function(t){addEventListener(t,function(e){window.__icSinkUnordered(e);},{capture:true,passive:true});});" +
            "window.__icChildReady=true;})();";
          (doc.head || doc.documentElement).appendChild(s);
          s.remove();
          if (!win.__icChildReady) {
            for (const t of ORDERED) win.addEventListener(t, record, true);
            for (const t of UNORDERED) win.addEventListener(t, recordUnordered, { capture: true, passive: true });
          }
        }
      }
      for (const f of win.document.querySelectorAll("iframe,frame")) {
        if (!f.__icLoadHook) {
          f.__icLoadHook = true;
          f.addEventListener("load", () => { try { install(f.contentWindow); } catch (_) {} });
        }
        try { if (f.contentWindow && f.contentDocument) installed = install(f.contentWindow) || installed; } catch (_) {}
      }
    } catch (_) {}
    return installed;
  }
  function frames(win, out) {
    out.push(win);
    for (const f of win.document.querySelectorAll("iframe,frame")) {
      try { if (f.contentDocument) frames(f.contentWindow, out); } catch (_) {}
    }
    return out;
  }
  function q(doc, sel) { try { return Array.from(doc.querySelectorAll(sel)); } catch (_) { return null; } }
  function round(v) { return Math.round(v * 100) / 100; }
  function scrollSignature() {
    const parts = [];
    for (const w of frames(top, [])) {
      parts.push(w.scrollX, w.scrollY);
      for (const e of w.document.querySelectorAll("*")) {
        if (e.scrollTop || e.scrollLeft) parts.push(path(e), e.scrollLeft, e.scrollTop);
      }
    }
    return JSON.stringify(parts);
  }
  function probe() {
    const reinstalled = install(top);
    const state = {
      href: location.href,
      historyDelta: history.length - (top.__icHistoryBase || 0),
      title: document.title,
      scroll: {}, scrollers: {}, active: null, selection: null,
      controls: {}, editables: {}, hover: [], focusVisible: [], activeEls: [],
      openDetails: [], openDialogs: [], popoverOpen: [], probes: {}, rects: {},
      recorderReinstalled: reinstalled,
    };
    // Each section is fail-soft: an engine API that throws becomes a compared
    // probeErrors entry instead of losing the whole state.
    const soft = (name, fn) => {
      try { fn(); } catch (e) {
        state.probeErrors = state.probeErrors || {};
        state.probeErrors[name] = String(e && e.message || e);
      }
    };
    for (const w of frames(top, [])) {
      const doc = w.document;
      const pre = w === top ? "" : framePrefix(w);
      soft(pre + "scroll", () => {
      state.scroll[pre + "window"] = [round(w.scrollX), round(w.scrollY)];
      for (const e of doc.querySelectorAll("*")) {
        if (e === doc.scrollingElement) continue;
        if (e.scrollTop || e.scrollLeft) state.scrollers[path(e)] = [round(e.scrollLeft), round(e.scrollTop)];
      }
      });
      soft(pre + "controls", () => {
      for (const e of doc.querySelectorAll("input,textarea,select")) {
        const v = {};
        if (e.localName === "select") { v.selectedIndex = e.selectedIndex; v.value = e.value; }
        else if (e.type === "checkbox" || e.type === "radio") v.checked = e.checked;
        else {
          v.value = e.value;
          try { if (e.selectionStart != null) { v.selectionStart = e.selectionStart; v.selectionEnd = e.selectionEnd; } } catch (_) {}
        }
        state.controls[path(e)] = v;
      }
      });
      soft(pre + "editables", () => {
        for (const e of doc.querySelectorAll("[contenteditable]")) state.editables[path(e)] = e.innerHTML;
      });
      soft(pre + "pseudo", () => {
        const hovered = q(doc, ":hover");
        if (hovered && hovered.length) state.hover.push(path(hovered[hovered.length - 1]));
        for (const [key, sel] of [["focusVisible", ":focus-visible"], ["activeEls", ":active"],
                                  ["openDetails", "details[open]"], ["openDialogs", "dialog[open]"],
                                  ["popoverOpen", ":popover-open"]]) {
          const found = q(doc, sel);
          if (found === null) { state[key] = "unsupported-selector"; continue; }
          if (Array.isArray(state[key])) for (const e of found) state[key].push(path(e));
        }
      });
      soft(pre + "frameLinks", () => {
        for (const f of childFrames(doc)) {
          const cw = f.contentWindow;
          state.frameLinks = state.frameLinks || {};
          state.frameLinks[path(f)] = { frameElement: cw.frameElement === f, parent: cw.parent === w,
            top: cw.top === top, document: cw.document === f.contentDocument };
        }
      });
      soft(pre + "probes", () => {
        for (const e of doc.querySelectorAll("[data-probe]")) state.probes[path(e)] = e.textContent;
        for (const e of doc.querySelectorAll("[data-rect]")) {
          const r = e.getBoundingClientRect();
          state.rects[path(e)] = [round(r.x), round(r.y), round(r.width), round(r.height)];
        }
      });
    }
    soft("active", () => {
      let a = document.activeElement;
      let activePath = path(a);
      while (a && (a.localName === "iframe" || a.localName === "frame") && a.contentDocument) {
        a = a.contentDocument.activeElement;
        activePath = path(a);
      }
      state.active = activePath;
    });
    soft("selection", () => {
      const sel = getSelection();
      if (sel) {
        state.selection = {
          type: sel.type,
          anchor: path(sel.anchorNode), anchorOffset: sel.anchorOffset,
          focus: path(sel.focusNode), focusOffset: sel.focusOffset,
          text: String(sel).replace(/\s+/g, " ").trim().slice(0, 200),
        };
      }
    });
    // Same-origin iframes keep their own selection.
    for (const w of frames(top, []).slice(1)) {
      soft(framePrefix(w) + "selection", () => {
        const s = w.getSelection();
        if (s && s.rangeCount && s.type !== "None") {
          state.frameSelections = state.frameSelections || {};
          state.frameSelections[framePrefix(w)] = { type: s.type, anchor: path(s.anchorNode), anchorOffset: s.anchorOffset,
            focus: path(s.focusNode), focusOffset: s.focusOffset, text: String(s).replace(/\s+/g, " ").trim().slice(0, 200) };
        }
      });
    }
    state.events = log.splice(0, log.length);
    state.unorderedEvents = Object.assign({}, unordered);
    for (const k of Object.keys(unordered)) delete unordered[k];
    return state;
  }
  function frameOffset(frameSel) {
    if (!frameSel) return { doc: document, x: 0, y: 0 };
    const f = document.querySelector(frameSel);
    if (!f) throw new Error("frame not found: " + frameSel);
    const r = f.getBoundingClientRect();
    const cs = getComputedStyle(f);
    return { doc: f.contentDocument,
      x: r.left + f.clientLeft + parseFloat(cs.paddingLeft || 0),
      y: r.top + f.clientTop + parseFloat(cs.paddingTop || 0) };
  }
  function charRect(el, index) {
    const doc = el.ownerDocument;
    const range = doc.createRange();
    if (typeof range.getClientRects === "function") {
      const walker = doc.createTreeWalker(el, 4);
      let n, remaining = index;
      while ((n = walker.nextNode())) {
        if (remaining < n.data.length) {
          range.setStart(n, remaining);
          range.setEnd(n, remaining + 1);
          const rects = range.getClientRects();
          return rects.length ? rects[0] : range.getBoundingClientRect();
        }
        remaining -= n.data.length;
      }
      throw new Error("char index out of range: " + index);
    }
    // Fallback for engines without Range geometry: lay out a hidden clone at
    // the element's position with the character wrapped in a span, measure
    // it, and remove the clone. The live DOM (and its text nodes) is untouched.
    top.__icCharFallback = true;
    const r = el.getBoundingClientRect();
    const cs = getComputedStyle(el);
    const clone = el.cloneNode(true);
    clone.removeAttribute("id");
    for (const p of ["font", "lineHeight", "letterSpacing", "wordSpacing", "whiteSpace", "padding",
                     "borderStyle", "borderWidth", "boxSizing", "textAlign", "textIndent"]) {
      clone.style[p] = cs[p];
    }
    Object.assign(clone.style, { position: "absolute", visibility: "hidden", margin: "0",
      left: r.left + (doc.defaultView.scrollX || 0) + "px", top: r.top + (doc.defaultView.scrollY || 0) + "px",
      width: cs.width, height: cs.height });
    doc.body.appendChild(clone);
    try {
      const walker = doc.createTreeWalker(clone, 4);
      let n, remaining = index;
      while ((n = walker.nextNode())) {
        if (remaining < n.data.length) {
          const span = doc.createElement("span");
          span.textContent = n.data.slice(remaining, remaining + 1);
          const parent = n.parentNode;
          parent.insertBefore(doc.createTextNode(n.data.slice(0, remaining)), n);
          parent.insertBefore(span, n);
          parent.insertBefore(doc.createTextNode(n.data.slice(remaining + 1)), n);
          parent.removeChild(n);
          const sr = span.getBoundingClientRect();
          return { left: sr.left, top: sr.top, width: sr.width, height: sr.height };
        }
        remaining -= n.data.length;
      }
      throw new Error("char index out of range: " + index);
    } finally {
      clone.remove();
    }
  }
  function resolve(t) {
    const fo = frameOffset(t.frame);
    const el = fo.doc.querySelector(t.sel);
    if (!el) throw new Error("selector not found: " + t.sel);
    top.__icCharFallback = false;
    const r = t.char != null ? charRect(el, t.char) : el.getBoundingClientRect();
    const at = t.at || [0.5, 0.5];
    const off = t.offset || [0, 0];
    const out = { x: round(fo.x + r.left + r.width * at[0] + off[0]),
                  y: round(fo.y + r.top + r.height * at[1] + off[1]),
                  rect: [round(r.left), round(r.top), round(r.width), round(r.height)] };
    if (top.__icCharFallback) out.charFallback = true;
    return out;
  }
  function startRaf() {
    top.__icRaf = 0;
    requestAnimationFrame(() => requestAnimationFrame(() => { top.__icRaf = 1; }));
    return 0;
  }
  top.__ic = { path, probe, resolve, install, scrollSignature, startRaf };
  install(top);
})()`;

// ---------------------------------------------------------------- drivers

const KEYS = {
  Tab: { code: "Tab", keyCode: 9 },
  Enter: { code: "Enter", keyCode: 13, text: "\r" },
  " ": { code: "Space", keyCode: 32, text: " " },
  Space: { key: " ", code: "Space", keyCode: 32, text: " " },
  Escape: { code: "Escape", keyCode: 27 },
  Backspace: { code: "Backspace", keyCode: 8 },
  Delete: { code: "Delete", keyCode: 46 },
  ArrowUp: { code: "ArrowUp", keyCode: 38 },
  ArrowDown: { code: "ArrowDown", keyCode: 40 },
  ArrowLeft: { code: "ArrowLeft", keyCode: 37 },
  ArrowRight: { code: "ArrowRight", keyCode: 39 },
  PageUp: { code: "PageUp", keyCode: 33 },
  PageDown: { code: "PageDown", keyCode: 34 },
  Home: { code: "Home", keyCode: 36 },
  End: { code: "End", keyCode: 35 },
  Shift: { code: "ShiftLeft", keyCode: 16 },
};
const MODIFIERS = { Alt: 1, Control: 2, Ctrl: 2, Meta: 4, Shift: 8 };

function keyEvents(spec) {
  const parts = spec.split("+");
  let name = parts.pop();
  if (name === "" && spec.endsWith("+")) name = "+";
  let modifiers = 0;
  for (const m of parts) {
    if (!(m in MODIFIERS)) throw new Error(`unknown modifier ${m} in ${spec}`);
    modifiers |= MODIFIERS[m];
  }
  let def = KEYS[name];
  let key = def?.key || name;
  if (!def) {
    if (name.length !== 1) throw new Error(`unknown key ${name}`);
    const upper = name.toUpperCase();
    const isLetter = /[A-Z]/.test(upper);
    const isDigit = /[0-9]/.test(name);
    def = {
      code: isLetter ? `Key${upper}` : isDigit ? `Digit${name}` : "",
      keyCode: isLetter || isDigit ? upper.charCodeAt(0) : 0,
      text: name,
    };
  }
  // Modified shortcuts (Ctrl+A ...) produce no text, as in Chromium.
  const text = modifiers & (MODIFIERS.Control | MODIFIERS.Alt | MODIFIERS.Meta) ? "" : def.text || "";
  const base = { key, code: def.code, windowsVirtualKeyCode: def.keyCode, modifiers };
  return [
    { type: "keyDown", ...base, ...(text ? { text, unmodifiedText: text } : {}) },
    { type: "keyUp", ...base },
  ];
}

function decodeValue(text) {
  if (text === undefined || text === "undefined") return undefined;
  return JSON.parse(text);
}

class RechromDriver {
  constructor(exe, width, height, outDir, label) {
    Object.assign(this, { exe, width, height, outDir, label });
    this.buttons = 0;
  }
  async launch() {
    const scratch = path.join(this.outDir, "_tmp");
    fs.mkdirSync(scratch, { recursive: true });
    this.stderrPath = path.join(this.outDir, `${this.label}.stderr.txt`);
    this.stderr = fs.createWriteStream(this.stderrPath);
    this.proc = spawn(this.exe, [
      "--headless", "--url", "about:blank", "--width", String(this.width), "--height", String(this.height),
      "--force-device-scale-factor", "1", "--devtools-port", "0", "--force-prefers-reduced-motion",
      // Same as Edge below: instant user scrolls (Settings::ScrollAnimatorEnabled).
      "--disable-smooth-scrolling",
    ], { stdio: ["ignore", "pipe", "pipe"], env: { ...process.env, TEMP: scratch, TMP: scratch } });
    this.proc.stderr.pipe(this.stderr);
    this.base = await new Promise((resolve, reject) => {
      let text = "";
      const timer = setTimeout(() => reject(new Error("Rechrom DevTools endpoint timeout")), 30000);
      this.proc.stdout.setEncoding("utf8");
      this.proc.stdout.on("data", chunk => {
        text += chunk;
        const m = text.match(/devtools-url\t(\S+)/);
        if (m) { clearTimeout(timer); resolve(m[1].replace(/\/$/, "")); }
      });
      this.proc.once("exit", code => { clearTimeout(timer); reject(new Error(`Rechrom exited early (${code})`)); });
    });
    this.proc.stdout.resume();
    // The HTTP endpoint comes up before the Page target is registered.
    const deadline = Date.now() + 30000;
    for (;;) {
      try { if ((await this.evaluate("1")) === 1) break; } catch (e) {
        if (Date.now() > deadline) throw new Error(`Rechrom target not ready: ${e.message}`);
      }
      await sleep(200);
    }
  }
  async api(method, params = {}) {
    const response = await fetch(this.base + "/api", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ method, params: { ...params, target_id: 1 } }),
      signal: AbortSignal.timeout(30000),
    });
    const value = await response.json();
    if (value.error !== undefined) throw new Error(String(value.error));
    return value.result || {};
  }
  // Runtime.evaluate on this transport returns no value; the value rides in a
  // thrown exception's message (as tools/site_compare.py runtime_string).
  async evaluate(expression) {
    const marker = "__IC_VALUE__";
    try {
      await this.api("Runtime.evaluate", {
        expression: `throw new Error(${JSON.stringify(marker)} + JSON.stringify((function(){ return (${expression}); })()))`,
      });
    } catch (error) {
      const message = String(error.message);
      const at = message.indexOf(marker);
      if (at >= 0) return decodeValue(message.slice(at + marker.length));
      throw new Error(`evaluate failed: ${message.slice(0, 500)}`);
    }
    throw new Error("evaluate returned without the value marker");
  }
  async run(expression) {
    await this.api("Runtime.evaluate", { expression });
  }
  async navigate(url) { await this.api("Page.navigate", { url }); }
  async mouse(type, x, y, button = "left", clickCount = 1) {
    if (type === "mousePressed") this.buttons = 1;
    const params = { type, x: Math.max(0, x), y: Math.max(0, y), clickCount };
    // Rechrom derives `buttons` of a move from its `button` (CDP-shaped).
    params.button = type === "mouseMoved" ? (this.buttons ? button : "none") : button;
    await this.api("Input.dispatchMouseEvent", params);
    if (type === "mouseReleased") this.buttons = 0;
  }
  async key(event) { await this.api("Input.dispatchKeyEvent", event); }
  async insertText(text) { await this.api("Input.insertText", { text }); }
  async wheel(x, y, dx, dy) {
    // Precise (pixel) wheel gesture, shaped as CDP Input.dispatchMouseEvent
    // mouseWheel builds it (devtools/protocol/input_handler.cc
    // CreateWebMouseEvent + InjectWheelEvent): one kPhaseBegan event carrying
    // the delta, then a zero-delta kPhaseEnded. A separate zero-delta began
    // would be dispatched by Blink as an extra DOM wheel event
    // (MouseWheelEventManager::HandleWheelEvent filters only MayBegin/Ended).
    const p = { x: Math.max(0, x), y: Math.max(0, y + RECHROM_WHEEL_Y_OFFSET), precise: true };
    await this.api("Input.dispatchWheel", { ...p, delta_x: dx, delta_y: dy, phase: "began" });
    await this.api("Input.dispatchWheel", { ...p, delta_x: 0, delta_y: 0, phase: "ended" });
  }
  async screenshot() {
    const r = await this.api("Page.captureScreenshot", {});
    return Buffer.from(r.data, "base64");
  }
  async close() {
    try { this.proc.kill(); } catch {}
    await new Promise(resolve => {
      if (this.proc.exitCode !== null) return resolve();
      const t = setTimeout(resolve, 5000);
      this.proc.once("exit", () => { clearTimeout(t); resolve(); });
    });
    this.stderr.end();
  }
  diagnostics() {
    try {
      const text = fs.readFileSync(this.stderrPath, "utf8");
      return text.split(/\r?\n/).filter(l => /panic|rechrom-page-error|BorrowMutError|already borrowed/.test(l)).slice(0, 10);
    } catch { return []; }
  }
}
// Input.dispatchWheel takes window CSS coordinates (toolbar included, see
// crates/browser/devtools WheelInjection) while mouse input takes page
// coordinates; apps/rechrom/src/chrome.rs HEIGHT is the toolbar height.
const RECHROM_WHEEL_Y_OFFSET = Number(process.env.IC_RECHROM_WHEEL_Y_OFFSET ?? 86);

class CDP {
  constructor(url) { this.url = url; this.nextId = 1; this.pending = new Map(); }
  async connect() {
    this.ws = new WebSocket(this.url);
    await new Promise((resolve, reject) => {
      this.ws.addEventListener("open", resolve, { once: true });
      this.ws.addEventListener("error", reject, { once: true });
    });
    this.ws.addEventListener("message", event => {
      const message = JSON.parse(event.data);
      if (!message.id) return;
      const pending = this.pending.get(message.id);
      if (!pending) return;
      this.pending.delete(message.id);
      if (message.error) pending.reject(new Error(`${pending.method}: ${JSON.stringify(message.error)}`));
      else pending.resolve(message.result || {});
    });
  }
  request(method, params = {}, sessionId, timeoutMs = 30000) {
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => { if (this.pending.delete(id)) reject(new Error(`${method} timeout`)); }, timeoutMs);
      this.pending.set(id, {
        method,
        resolve: v => { clearTimeout(timer); resolve(v); },
        reject: e => { clearTimeout(timer); reject(e); },
      });
      this.ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  }
}

class EdgeDriver {
  constructor(exe, width, height, outDir, label) {
    Object.assign(this, { exe, width, height, outDir, label });
    this.buttons = 0;
  }
  async launch() {
    const scratch = path.join(this.outDir, "_tmp");
    fs.mkdirSync(scratch, { recursive: true });
    this.profile = fs.mkdtempSync(path.join(this.outDir, `_profile-${this.label}-`));
    // Flags mirror tools/chrome_site_capture.mjs (software raster, sRGB,
    // DPR 1, reduced motion). Edge's Fluent overlay scrollbars are disabled so
    // scrollbars take layout space as Chromium's classic scrollbars do.
    // --disable-smooth-scrolling: WebPreferences::enable_scroll_animator
    // otherwise follows the OS (gfx::Animation::ScrollAnimationsEnabledBySystem,
    // off in a remote session, on at a desktop console), and
    // --force-prefers-reduced-motion does not turn it off. Both browsers get
    // the switch so keyboard/wheel scrolls are instant and deterministic.
    this.proc = spawn(this.exe, [
      "--headless=new", "--remote-debugging-port=0", "--remote-allow-origins=*",
      `--user-data-dir=${this.profile}`, `--window-size=${this.width},${this.height}`,
      "--force-device-scale-factor=1", "--force-color-profile=srgb", "--disable-gpu",
      "--force-prefers-reduced-motion", "--disable-smooth-scrolling",
      "--disable-features=msOverlayScrollbarWinStyle,msOverlayScrollbarWinStyleAnimation,OverlayScrollbar,msEdgeFluentOverlayScrollbar",
      "--disable-background-networking", "--disable-component-update", "--disable-default-apps",
      "--disable-extensions", "--disable-sync", "--no-first-run", "--no-default-browser-check",
      "--allow-file-access-from-files",
      "about:blank",
    ], { stdio: ["ignore", "ignore", "ignore"], env: { ...process.env, TEMP: scratch, TMP: scratch } });
    const portFile = path.join(this.profile, "DevToolsActivePort");
    const deadline = Date.now() + 30000;
    let wsUrl = null;
    while (Date.now() < deadline) {
      if (fs.existsSync(portFile)) {
        const [port, wsPath] = fs.readFileSync(portFile, "utf8").split(/\r?\n/);
        if (port && wsPath) { wsUrl = `ws://127.0.0.1:${port}${wsPath}`; break; }
      }
      if (this.proc.exitCode !== null) throw new Error(`Edge exited early (${this.proc.exitCode})`);
      await sleep(100);
    }
    if (!wsUrl) throw new Error("Edge DevToolsActivePort timeout");
    this.cdp = new CDP(wsUrl);
    await this.cdp.connect();
    const { targetId } = await this.cdp.request("Target.createTarget", { url: "about:blank" });
    const { sessionId } = await this.cdp.request("Target.attachToTarget", { targetId, flatten: true });
    this.session = sessionId;
    const s = (m, p) => this.cdp.request(m, p, sessionId);
    await s("Page.enable", {});
    await s("Runtime.enable", {});
    await s("Emulation.setDeviceMetricsOverride", { width: this.width, height: this.height, deviceScaleFactor: 1, mobile: false });
    await s("Emulation.setEmulatedMedia", { media: "screen", features: [
      { name: "prefers-color-scheme", value: "light" }, { name: "prefers-reduced-motion", value: "reduce" }] });
    await s("Emulation.setFocusEmulationEnabled", { enabled: true });
    await s("Page.bringToFront", {});
  }
  send(method, params = {}) { return this.cdp.request(method, params, this.session); }
  async evaluate(expression) {
    const r = await this.send("Runtime.evaluate", {
      expression: `JSON.stringify((function(){ return (${expression}); })())`, returnByValue: true,
    });
    if (r.exceptionDetails) {
      throw new Error(`evaluate failed: ${r.exceptionDetails.exception?.description || r.exceptionDetails.text}`.slice(0, 500));
    }
    return decodeValue(r.result?.value);
  }
  async run(expression) {
    const r = await this.send("Runtime.evaluate", { expression });
    if (r.exceptionDetails) throw new Error(`evaluate failed: ${r.exceptionDetails.exception?.description || r.exceptionDetails.text}`);
  }
  async navigate(url) {
    const r = await this.send("Page.navigate", { url });
    if (r.errorText) throw new Error(r.errorText);
  }
  async mouse(type, x, y, button = "left", clickCount = 1) {
    if (type === "mousePressed") this.buttons = button === "right" ? 2 : button === "middle" ? 4 : 1;
    const params = { type, x, y, clickCount, button: type === "mouseMoved" && !this.buttons ? "none" : button,
      buttons: type === "mouseReleased" ? 0 : this.buttons };
    await this.send("Input.dispatchMouseEvent", params);
    if (type === "mouseReleased") this.buttons = 0;
  }
  async key(event) { await this.send("Input.dispatchKeyEvent", event); }
  async insertText(text) { await this.send("Input.insertText", { text }); }
  async wheel(x, y, dx, dy) {
    await this.send("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX: dx, deltaY: dy });
  }
  async screenshot() {
    const r = await this.send("Page.captureScreenshot", { format: "png", fromSurface: true, captureBeyondViewport: false });
    return Buffer.from(r.data, "base64");
  }
  async close() {
    // Browser.close exits every Edge child process; killing only the main
    // process can leave renderers holding memory on Windows.
    try { await this.cdp?.request("Browser.close", {}, undefined, 5000); } catch {}
    try { this.cdp?.ws?.close(); } catch {}
    await new Promise(resolve => {
      if (this.proc.exitCode !== null) return resolve();
      const t = setTimeout(resolve, 5000);
      this.proc.once("exit", () => { clearTimeout(t); resolve(); });
    });
    if (this.proc.exitCode === null) {
      if (process.platform === "win32") {
        try { spawn("taskkill", ["/T", "/F", "/PID", String(this.proc.pid)], { stdio: "ignore" }); } catch {}
      } else {
        try { this.proc.kill("SIGKILL"); } catch {}
      }
      await sleep(1000);
    }
    for (let i = 0; i < 10; i++) {
      try { fs.rmSync(this.profile, { recursive: true, force: true }); break; } catch { await sleep(300); }
    }
  }
  diagnostics() { return []; }
}

// ---------------------------------------------------------------- scenario runner

async function evaluateRetry(driver, expression, tries = 3) {
  let last;
  for (let i = 0; i < tries; i++) {
    try { return await driver.evaluate(expression); } catch (e) { last = e; await sleep(200); }
  }
  throw last;
}

async function settle(driver) {
  // Two animation frames, then a short grace period, then wait until every
  // scroll offset is stable (smooth scrolls and keyboard scroll animations).
  try {
    await driver.run("window.__ic && window.__ic.startRaf()");
    const deadline = Date.now() + 3000;
    while (Date.now() < deadline) {
      if (await driver.evaluate("window.__icRaf === 1")) break;
      await sleep(30);
    }
  } catch {}
  await sleep(150);
  let previous = null;
  const deadline = Date.now() + 4000;
  while (Date.now() < deadline) {
    const sig = await evaluateRetry(driver, "window.__ic ? window.__ic.scrollSignature() : ''");
    if (sig === previous) break;
    previous = sig;
    await sleep(120);
  }
}

async function loadScenario(driver, url) {
  await driver.mouse("mouseMoved", 0, 0, "none");
  await driver.navigate(url);
  const deadline = Date.now() + 20000;
  let ready = false;
  await sleep(200);
  while (Date.now() < deadline) {
    try {
      const s = await driver.evaluate("location.href + '|' + document.readyState");
      if (s === `${url}|complete`) { ready = true; break; }
    } catch {}
    await sleep(100);
  }
  if (!ready) throw new Error(`load timeout for ${url}`);
  await evaluateRetry(driver, "document.fonts ? document.fonts.status : 'n/a'");
  await driver.run(PAGE_LIB);
  await driver.run("window.__icHistoryBase = history.length");
  await settle(driver);
}

async function resolvePoint(driver, target) {
  if (!target) throw new Error("step has no target");
  let p;
  if (target.sel) p = await driver.evaluate(`window.__ic.resolve(${JSON.stringify(target)})`);
  else if (typeof target.x === "number" && typeof target.y === "number") p = { x: target.x, y: target.y };
  else throw new Error(`bad target ${JSON.stringify(target)}`);
  // Input outside the viewport is clamped by one transport and not the
  // other; reject it so a scenario bug never reads as a browser difference.
  if (!(p.x >= 0 && p.y >= 0 && p.x < driver.width && p.y < driver.height)) {
    throw new Error(`target outside the viewport: ${JSON.stringify(target)} -> (${p.x}, ${p.y})`);
  }
  return p;
}

function stepTarget(step) {
  if (step.target) return step.target;
  if (step.sel || step.x !== undefined) return step;
  return null;
}

async function clickAt(driver, p, count, button) {
  await driver.mouse("mouseMoved", p.x, p.y);
  await sleep(30);
  for (let c = 1; c <= count; c++) {
    await driver.mouse("mousePressed", p.x, p.y, button, c);
    await sleep(30);
    await driver.mouse("mouseReleased", p.x, p.y, button, c);
    await sleep(40);
  }
}

async function performStep(driver, step) {
  const info = {};
  switch (step.do) {
    case "move": case "hover": {
      const p = await resolvePoint(driver, stepTarget(step));
      info.point = p;
      await driver.mouse("mouseMoved", p.x, p.y);
      break;
    }
    case "click": {
      const p = await resolvePoint(driver, stepTarget(step));
      info.point = p;
      await clickAt(driver, p, step.count || 1, step.button || "left");
      break;
    }
    case "down": case "up": {
      const p = await resolvePoint(driver, stepTarget(step));
      info.point = p;
      if (step.do === "down") {
        await driver.mouse("mouseMoved", p.x, p.y);
        await sleep(30);
        await driver.mouse("mousePressed", p.x, p.y, step.button || "left", 1);
      } else {
        await driver.mouse("mouseReleased", p.x, p.y, step.button || "left", 1);
      }
      break;
    }
    case "drag": {
      const a = await resolvePoint(driver, step.from);
      const b = await resolvePoint(driver, step.to);
      info.from = a; info.to = b;
      const n = step.n || 8;
      await driver.mouse("mouseMoved", a.x, a.y);
      await sleep(30);
      await driver.mouse("mousePressed", a.x, a.y, "left", 1);
      await sleep(30);
      for (let k = 1; k <= n; k++) {
        await driver.mouse("mouseMoved", a.x + (b.x - a.x) * k / n, a.y + (b.y - a.y) * k / n);
        await sleep(30);
      }
      await driver.mouse("mouseReleased", b.x, b.y, "left", 1);
      break;
    }
    case "wheel": {
      const p = await resolvePoint(driver, stepTarget(step));
      info.point = p;
      await driver.mouse("mouseMoved", p.x, p.y);
      await sleep(30);
      await driver.wheel(p.x, p.y, step.dx || 0, step.dy || 0);
      await sleep(300);
      break;
    }
    case "key": case "tab": {
      const spec = step.do === "tab" ? (step.shift ? "Shift+Tab" : "Tab") : step.key;
      const repeat = step.do === "tab" ? (step.n || 1) : (step.repeat || 1);
      for (let i = 0; i < repeat; i++) {
        for (const event of keyEvents(spec)) {
          await driver.key(event);
          await sleep(20);
        }
        await sleep(40);
      }
      break;
    }
    case "type":
      await driver.insertText(step.text);
      break;
    case "wait":
      await sleep(step.ms || 0);
      break;
    default:
      throw new Error(`unknown step kind ${step.do}`);
  }
  return info;
}

function stepName(step, index) {
  if (step.name) return `${String(index).padStart(2, "0")}_${step.name}`.replace(/[^A-Za-z0-9_.-]+/g, "_");
  return `${String(index).padStart(2, "0")}_${step.do}`;
}

async function runScenario(driver, scenario, scenarioDir, label) {
  const results = [];
  const record = async (name, info, error) => {
    let state = null, stateError = null;
    try { await settle(driver); } catch {}
    try { state = await evaluateRetry(driver, "window.__ic.probe()"); } catch (e) { stateError = String(e.message || e); }
    let png = null;
    try {
      png = await driver.screenshot();
      fs.writeFileSync(path.join(scenarioDir, `${name}_${label}.png`), png);
    } catch (e) { stateError = (stateError ? stateError + "; " : "") + `screenshot: ${e.message}`; }
    results.push({ name, info, error, state, stateError, png });
  };
  try {
    await loadScenario(driver, scenario.fileUrl);
  } catch (e) {
    results.push({ name: "00_load", error: String(e.message || e), state: null, png: null });
    return results;
  }
  await record("00_load", {}, null);
  // A page that stops answering (evaluate/screenshot time out twice in a row)
  // is recorded once; the remaining steps are marked skipped, not retried.
  const unresponsive = r => /timed out|timeout/i.test(`${r.error || ""} ${r.stateError || ""}`);
  let strikes = unresponsive(results[0]) ? 1 : 0;
  for (let i = 0; i < scenario.steps.length; i++) {
    const step = scenario.steps[i];
    const name = stepName(step, i + 1);
    if (strikes >= 2) {
      results.push({ name, info: {}, error: "skipped: page unresponsive", state: null, png: null });
      continue;
    }
    let info = {}, error = null;
    try { info = await performStep(driver, step); } catch (e) { error = String(e.message || e); }
    await record(name, info, error);
    strikes = unresponsive(results[results.length - 1]) ? strikes + 1 : 0;
  }
  return results;
}

// ---------------------------------------------------------------- PNG

const CRC_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c >>> 0;
  }
  return t;
})();
function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function decodePng(buf) {
  if (buf.readUInt32BE(0) !== 0x89504e47) throw new Error("not a PNG");
  let pos = 8, ihdr = null, palette = null, trns = null;
  const idat = [];
  while (pos < buf.length) {
    const len = buf.readUInt32BE(pos);
    const type = buf.toString("latin1", pos + 4, pos + 8);
    const data = buf.subarray(pos + 8, pos + 8 + len);
    if (type === "IHDR") ihdr = { width: data.readUInt32BE(0), height: data.readUInt32BE(4), depth: data[8], color: data[9], interlace: data[12] };
    else if (type === "PLTE") palette = data;
    else if (type === "tRNS") trns = data;
    else if (type === "IDAT") idat.push(data);
    else if (type === "IEND") break;
    pos += 12 + len;
  }
  if (!ihdr) throw new Error("PNG without IHDR");
  const { width, height, depth, color, interlace } = ihdr;
  if (depth !== 8) throw new Error(`unsupported PNG bit depth ${depth}`);
  if (interlace) throw new Error("interlaced PNG unsupported");
  const channels = { 0: 1, 2: 3, 3: 1, 4: 2, 6: 4 }[color];
  if (!channels) throw new Error(`unsupported PNG color type ${color}`);
  const raw = zlib.inflateSync(Buffer.concat(idat));
  const stride = width * channels;
  const bpp = channels;
  const cur = Buffer.alloc(stride);
  let prev = Buffer.alloc(stride);
  const out = Buffer.alloc(width * height * 4);
  let rp = 0;
  for (let y = 0; y < height; y++) {
    const filter = raw[rp++];
    for (let x = 0; x < stride; x++) {
      const v = raw[rp++];
      const a = x >= bpp ? cur[x - bpp] : 0;
      const b = prev[x];
      const c = x >= bpp ? prev[x - bpp] : 0;
      let r;
      switch (filter) {
        case 0: r = v; break;
        case 1: r = v + a; break;
        case 2: r = v + b; break;
        case 3: r = v + ((a + b) >> 1); break;
        case 4: {
          const p = a + b - c, pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c);
          r = v + (pa <= pb && pa <= pc ? a : pb <= pc ? b : c);
          break;
        }
        default: throw new Error(`bad PNG filter ${filter}`);
      }
      cur[x] = r & 0xff;
    }
    for (let x = 0; x < width; x++) {
      const o = (y * width + x) * 4;
      const s = x * channels;
      if (color === 6) { out[o] = cur[s]; out[o + 1] = cur[s + 1]; out[o + 2] = cur[s + 2]; out[o + 3] = cur[s + 3]; }
      else if (color === 2) { out[o] = cur[s]; out[o + 1] = cur[s + 1]; out[o + 2] = cur[s + 2]; out[o + 3] = 255; }
      else if (color === 0) { out[o] = out[o + 1] = out[o + 2] = cur[s]; out[o + 3] = 255; }
      else if (color === 4) { out[o] = out[o + 1] = out[o + 2] = cur[s]; out[o + 3] = cur[s + 1]; }
      else {
        const i = cur[s];
        out[o] = palette[i * 3]; out[o + 1] = palette[i * 3 + 1]; out[o + 2] = palette[i * 3 + 2];
        out[o + 3] = trns && i < trns.length ? trns[i] : 255;
      }
    }
    const t = prev; prev = Buffer.from(cur); cur.fill(0); void t;
  }
  return { width, height, rgba: out };
}

function encodePngRgb(width, height, rgb) {
  const raw = Buffer.alloc((width * 3 + 1) * height);
  for (let y = 0; y < height; y++) {
    raw[y * (width * 3 + 1)] = 0;
    rgb.copy(raw, y * (width * 3 + 1) + 1, y * width * 3, (y + 1) * width * 3);
  }
  const chunk = (type, data) => {
    const len = Buffer.alloc(4); len.writeUInt32BE(data.length);
    const td = Buffer.concat([Buffer.from(type, "latin1"), data]);
    const crc = Buffer.alloc(4); crc.writeUInt32BE(crc32(td));
    return Buffer.concat([len, td, crc]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0); ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; ihdr[9] = 2; ihdr[10] = 0; ihdr[11] = 0; ihdr[12] = 0;
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr), chunk("IDAT", zlib.deflateSync(raw)), chunk("IEND", Buffer.alloc(0)),
  ]);
}

// Union mask over every RGBA channel, as tools/pixel_diff.py; the diff image
// is the absolute RGB difference brightened 4x.
function pixelDiff(pngA, pngB, diffPath) {
  if (!pngA || !pngB) return { error: "missing screenshot" };
  const a = decodePng(pngA), b = decodePng(pngB);
  if (a.width !== b.width || a.height !== b.height) {
    return { error: "size mismatch", sizes: [[a.width, a.height], [b.width, b.height]] };
  }
  let changed = 0, x0 = Infinity, y0 = Infinity, x1 = -1, y1 = -1;
  const rgb = Buffer.alloc(a.width * a.height * 3);
  for (let y = 0; y < a.height; y++) {
    for (let x = 0; x < a.width; x++) {
      const i = (y * a.width + x) * 4;
      const dr = Math.abs(a.rgba[i] - b.rgba[i]), dg = Math.abs(a.rgba[i + 1] - b.rgba[i + 1]);
      const db = Math.abs(a.rgba[i + 2] - b.rgba[i + 2]), da = Math.abs(a.rgba[i + 3] - b.rgba[i + 3]);
      if (dr | dg | db | da) {
        changed++;
        if (x < x0) x0 = x; if (y < y0) y0 = y; if (x > x1) x1 = x; if (y > y1) y1 = y;
        const o = (y * a.width + x) * 3;
        rgb[o] = Math.min(255, dr * 4); rgb[o + 1] = Math.min(255, dg * 4); rgb[o + 2] = Math.min(255, db * 4);
      }
    }
  }
  const result = { changed_pixels: changed, total_pixels: a.width * a.height,
    bbox: changed ? [x0, y0, x1 + 1, y1 + 1] : null };
  if (changed && diffPath) fs.writeFileSync(diffPath, encodePngRgb(a.width, a.height, rgb));
  return result;
}

// ---------------------------------------------------------------- comparison

const near = (a, b) => Math.abs(a - b) <= 1;
function nearList(a, b) {
  return Array.isArray(a) && Array.isArray(b) && a.length === b.length && a.every((v, i) => near(v, b[i]));
}
function stable(v) { return JSON.stringify(v); }

function compareStates(A, B, labels) {
  const diffs = [];
  const add = (field, a, b) => diffs.push({ field, [labels[0]]: a, [labels[1]]: b });
  if (!A || !B) { add("state", A ? "ok" : null, B ? "ok" : null); return diffs; }
  for (const key of ["href", "historyDelta", "title", "active", "hover"]) {
    if (stable(A[key]) !== stable(B[key])) add(key, A[key], B[key]);
  }
  for (const key of ["focusVisible", "activeEls", "openDetails", "openDialogs", "popoverOpen"]) {
    if (stable(A[key]) !== stable(B[key])) add(key, A[key], B[key]);
  }
  for (const group of ["scroll", "scrollers", "rects"]) {
    const keys = new Set([...Object.keys(A[group] || {}), ...Object.keys(B[group] || {})]);
    for (const k of [...keys].sort()) {
      const a = A[group]?.[k], b = B[group]?.[k];
      const zero = group === "rects" ? undefined : [0, 0];
      if (!nearList(a ?? zero, b ?? zero)) add(`${group}[${k}]`, a ?? null, b ?? null);
    }
  }
  for (const group of ["controls", "probes", "frameLinks", "probeErrors"]) {
    const keys = new Set([...Object.keys(A[group] || {}), ...Object.keys(B[group] || {})]);
    for (const k of [...keys].sort()) {
      const a = A[group]?.[k], b = B[group]?.[k];
      if (a && b && typeof a === "object") {
        for (const p of new Set([...Object.keys(a), ...Object.keys(b)])) {
          if (stable(a[p]) !== stable(b[p])) add(`${group}[${k}].${p}`, a[p] ?? null, b[p] ?? null);
        }
      } else if (stable(a) !== stable(b)) add(`${group}[${k}]`, a ?? null, b ?? null);
    }
  }
  const normHtml = s => (s == null ? s : s.replace(/\s+/g, " ").trim());
  const editKeys = new Set([...Object.keys(A.editables || {}), ...Object.keys(B.editables || {})]);
  for (const k of [...editKeys].sort()) {
    if (normHtml(A.editables?.[k]) !== normHtml(B.editables?.[k])) add(`editables[${k}]`, A.editables?.[k] ?? null, B.editables?.[k] ?? null);
  }
  const selections = [["selection", A.selection, B.selection]];
  const frameKeys = new Set([...Object.keys(A.frameSelections || {}), ...Object.keys(B.frameSelections || {})]);
  for (const k of frameKeys) selections.push([`frameSelections[${k}]`, A.frameSelections?.[k], B.frameSelections?.[k]]);
  for (const [name, a, b] of selections) {
    if (!a || !b) { if (stable(a) !== stable(b)) add(name, a ?? null, b ?? null); continue; }
    for (const p of ["type", "anchor", "anchorOffset", "focus", "focusOffset", "text"]) {
      if (stable(a[p]) !== stable(b[p])) add(`${name}.${p}`, a[p], b[p]);
    }
  }
  return diffs;
}

// Ordered events are compared twice: structurally (type@target sequence; the
// first divergence is reported) and, where the structure matches, field by
// field (button, detail, key, inputType, related, ...), summarised as
// distinct "field: a/b xN" differences so one systematic field bug does not
// mask every later structural divergence.
function compareEvents(A, B, labels) {
  if (!A || !B) return { ok: false, note: "missing state" };
  const ea = A.events || [], eb = B.events || [];
  const out = { ok: true, counts: [ea.length, eb.length] };
  const shape = e => (e ? `${e.type}@${e.target}` : null);
  const n = Math.max(ea.length, eb.length);
  let structural = n;
  for (let i = 0; i < n; i++) {
    if (shape(ea[i]) !== shape(eb[i])) {
      structural = i;
      out.ok = false;
      out.firstDivergence = { index: i, [labels[0]]: ea[i] ?? null, [labels[1]]: eb[i] ?? null };
      break;
    }
  }
  const fieldDiffs = new Map();
  for (let i = 0; i < structural; i++) {
    const a = ea[i], b = eb[i];
    for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) {
      if (stable(a[k]) !== stable(b[k])) {
        const key = `${a.type}.${k}: ${stable(a[k] ?? null)}/${stable(b[k] ?? null)}`;
        fieldDiffs.set(key, (fieldDiffs.get(key) || 0) + 1);
      }
    }
  }
  if (fieldDiffs.size) {
    out.ok = false;
    out.fieldDiffs = [...fieldDiffs].map(([k, c]) => (c > 1 ? `${k} x${c}` : k));
  }
  // Unordered: compare the set of (type@target), not counts.
  const ua = Object.keys(A.unorderedEvents || {}).sort(), ub = Object.keys(B.unorderedEvents || {}).sort();
  const onlyA = ua.filter(k => !ub.includes(k)), onlyB = ub.filter(k => !ua.includes(k));
  if (onlyA.length || onlyB.length) {
    out.ok = false;
    out.unordered = { [`only_${labels[0]}`]: onlyA, [`only_${labels[1]}`]: onlyB };
  }
  return out;
}

function describeEvent(e) {
  if (!e) return "(none)";
  let s = `${e.type}@${e.target}`;
  if (e.key !== undefined) s += `[${e.key}]`;
  if (e.inputType !== undefined) s += `[${e.inputType}${e.data != null ? ":" + JSON.stringify(e.data) : ""}]`;
  if (e.button !== undefined) s += `{button ${e.button}}`;
  if (e.detail !== undefined) s += `{detail ${e.detail}}`;
  if (e.trusted === false) s += "{untrusted}";
  if (e.related !== undefined) s += `{related ${e.related}}`;
  if (e.newState !== undefined) s += `{${e.oldState}->${e.newState}}`;
  return s;
}

// ---------------------------------------------------------------- main

// Every scenario gets a fresh browser process (and Edge profile), so state
// such as focus, hover, history or a hung page never leaks across scenarios.
async function runAll(driverFactory, label, scenarios, outDir) {
  const all = { __diagnostics: {} };
  for (const scenario of scenarios) {
    const dir = path.join(outDir, scenario.id);
    fs.mkdirSync(dir, { recursive: true });
    const started = Date.now();
    const driver = driverFactory(`${label}`, scenario.id);
    try {
      await driver.launch();
      all[scenario.id] = await runScenario(driver, scenario, dir, label);
    } catch (e) {
      all[scenario.id] = [{ name: "00_load", error: `scenario aborted: ${e.message || e}`, state: null, png: null }];
    } finally {
      await driver.close();
      const d = driver.diagnostics();
      if (d.length) all.__diagnostics[scenario.id] = d;
      // Keep each browser's raw states on disk, so an interrupted run still
      // leaves inspectable data.
      fs.writeFileSync(path.join(dir, `${label}.states.json`), JSON.stringify(
        (all[scenario.id] || []).map(({ png, ...rest }) => rest), null, 1));
    }
    process.stderr.write(`[${label}] ${scenario.id} ${((Date.now() - started) / 1000).toFixed(1)}s\n`);
  }
  return all;
}

function pad(s, n) { s = String(s); return s.length >= n ? s : s + " ".repeat(n - s.length); }

async function main() {
  const args = parseArgs(process.argv.slice(2));
  const scenarioFile = path.resolve(args.scenarios);
  let scenarios = JSON.parse(fs.readFileSync(scenarioFile, "utf8"));
  if (args.only) scenarios = scenarios.filter(s => args.only.includes(s.id));
  if (!scenarios.length) throw new Error("no scenarios selected");
  for (const s of scenarios) {
    s.fileUrl = /^[a-z]+:/i.test(s.url) && !/^[a-z]:[\\/]/i.test(s.url)
      ? s.url : pathToFileURL(path.resolve(path.dirname(scenarioFile), s.url)).href;
  }
  const outDir = path.resolve(args.out);
  fs.mkdirSync(outDir, { recursive: true });

  const make = kind => (label, scenarioId) => kind === "rechrom"
    ? new RechromDriver(path.resolve(args.rechrom), args.width, args.height, path.join(outDir, scenarioId), label)
    : new EdgeDriver(args.edge, args.width, args.height, path.join(outDir, scenarioId), label);
  let runs;
  if (args.selfCheck) {
    runs = [[make(args.selfCheck), `${args.selfCheck}1`], [make(args.selfCheck), `${args.selfCheck}2`]];
  } else {
    runs = [[make("rechrom"), "rechrom"], [make("edge"), "edge"]];
  }
  const labels = runs.map(r => r[1]);
  const results = [];
  for (const [factory, label] of runs) results.push(await runAll(factory, label, scenarios, outDir));
  for (const s of scenarios) {
    try { fs.rmSync(path.join(outDir, s.id, "_tmp"), { recursive: true, force: true }); } catch {}
  }

  const report = { labels, width: args.width, height: args.height, generated: new Date().toISOString(),
    diagnostics: { [labels[0]]: results[0].__diagnostics, [labels[1]]: results[1].__diagnostics }, scenarios: {} };
  const rows = [];
  const totals = { steps: 0, stateDiff: 0, eventDiff: 0, pixelDiff: 0, errors: 0 };
  for (const scenario of scenarios) {
    const ra = results[0][scenario.id] || [], rb = results[1][scenario.id] || [];
    const steps = [];
    const n = Math.max(ra.length, rb.length);
    for (let i = 0; i < n; i++) {
      const a = ra[i], b = rb[i];
      const name = a?.name || b?.name;
      const stateDiffs = compareStates(a?.state, b?.state, labels);
      const events = compareEvents(a?.state, b?.state, labels);
      let pixels;
      try {
        pixels = pixelDiff(a?.png, b?.png, path.join(outDir, scenario.id, `${name}_diff.png`));
      } catch (e) { pixels = { error: String(e.message || e) }; }
      const errors = {};
      if (a?.error) errors[labels[0]] = a.error;
      if (b?.error) errors[labels[1]] = b.error;
      if (a?.stateError) errors[`${labels[0]}_probe`] = a.stateError;
      if (b?.stateError) errors[`${labels[1]}_probe`] = b.stateError;
      steps.push({ name, errors, stateDiffs, events, pixels,
        info: { [labels[0]]: a?.info, [labels[1]]: b?.info },
        state: { [labels[0]]: a?.state, [labels[1]]: b?.state } });
      totals.steps++;
      if (stateDiffs.length) totals.stateDiff++;
      if (!events.ok) totals.eventDiff++;
      if (pixels.changed_pixels) totals.pixelDiff++;
      if (Object.keys(errors).length) totals.errors++;
      let ev = "ok";
      if (!events.ok) {
        const parts = [];
        if (events.note) parts.push(events.note);
        if (events.firstDivergence) {
          const d = events.firstDivergence;
          parts.push(`#${d.index}: ${describeEvent(d[labels[0]])} vs ${describeEvent(d[labels[1]])}`);
        }
        if (events.fieldDiffs) parts.push(`fields: ${events.fieldDiffs.join(", ")}`);
        if (events.unordered) {
          const u = events.unordered;
          parts.push(`unordered: only ${labels[0]} [${u[`only_${labels[0]}`].join(" ")}] only ${labels[1]} [${u[`only_${labels[1]}`].join(" ")}]`);
        }
        ev = parts.join(" | ");
      }
      rows.push([scenario.id, name,
        stateDiffs.length ? `DIFF(${stateDiffs.length})` : "ok",
        ev,
        pixels.error ? `ERR ${pixels.error}` : String(pixels.changed_pixels),
        Object.keys(errors).length ? "ERR" : ""]);
    }
    report.scenarios[scenario.id] = { url: scenario.fileUrl, steps };
  }
  report.totals = totals;
  fs.writeFileSync(path.join(outDir, "report.json"), JSON.stringify(report, null, 2));

  const header = ["scenario", "step", "STATE", "EVENTS", "PIXELS", ""];
  const widths = [18, 26, 9, 0, 8, 3];
  const line = r => `${pad(r[0], widths[0])} ${pad(r[1], widths[1])} ${pad(r[2], widths[2])} ${pad(r[4], widths[4])} ${pad(r[5], widths[5])} ${r[3]}`;
  console.log(`${labels[0]} vs ${labels[1]}`);
  console.log(line(header));
  for (const r of rows) console.log(line(r));
  console.log(`steps ${totals.steps}: state diffs ${totals.stateDiff}, event diffs ${totals.eventDiff}, pixel diffs ${totals.pixelDiff}, step errors ${totals.errors}`);
  for (const l of labels) {
    for (const [sid, d] of Object.entries(report.diagnostics[l] || {})) {
      console.log(`${l} diagnostics (${sid}):\n  ${d.join("\n  ")}`);
    }
  }
  console.log(`report: ${path.join(outDir, "report.json")}`);
}

main().catch(error => {
  console.error(error?.stack || String(error));
  process.exit(1);
});
