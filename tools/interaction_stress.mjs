#!/usr/bin/env node
// Adversarial interaction stress tester: Rechrom vs Microsoft Edge.
//
// Where tools/site_journey.mjs walks one gentle journey per site and stops at
// the first difference, this tool hammers three input families on each page
// and keeps going after a divergence (it records it, resyncs by reload and
// continues), so one bug does not hide the next:
//
//   tap     buttons and ARIA widgets: centre, 1px inside each border-box
//           corner, double-click, two clicks 40 ms apart, press-move-out-
//           release (cancelled click), right-click, and a click right after a
//           wheel scroll brought the target near the viewport bottom.
//   input   text fields, textareas, contenteditable, checkbox/radio, select,
//           number, range: caret clicks at start/middle/end, typing, Ctrl+A,
//           Backspace, arrows with and without Shift, Home/End, word
//           double-click, Enter (submission is blocked), Tab out.
//   scroll  wheel bursts without waits, reversals, End/Home/PageDown/Space/
//           ArrowDown on the body, nested scrollers to their end and beyond
//           (chaining, overscroll-behavior), wheel over an iframe, root
//           scrollbar thumb drag and track click, :hover after scrolling and
//           an immediate click.
//
// Edge runs first: it takes an inventory of the loaded page, builds the plan
// (element keys, seeded choice when capping) and runs it. Rechrom then runs
// the same plan, resolving each key against its own DOM. After every action
// one evaluate collects the event log (capture-phase recorder on window),
// focus, the touched control's value/selection/checked state, scroll offsets,
// the :hover chain, the URL and crash/hang status. Screenshots are taken only
// at the end of each family. One browser process at a time.
//
// Zero dependencies: Node >= 22.
//
//   node tools/interaction_stress.mjs --rechrom <rechrom.exe> --sites <id,id|all|fixtures> --out <dir>
//     [--families tap,input,scroll] [--fixtures-only] [--seed N] [--edge <msedge.exe>]
//     [--tap-cap 15] [--input-cap 6] [--scroller-cap 4] [--edge-runs 1|2]
//     [--pixel-threshold 0.01] [--recompare] [--report-only] [--list]
//
// --edge-runs 2 adds a second Edge run (the journey's noise idea): any
// finding class/field that also differs between the two Edge runs at the same
// action is masked. --recompare rebuilds each site's stress.json from its
// saved runs.json.gz; --report-only rewrites summary.json/report.html.
//
// Output: <out>/<site>/stress.json (every finding with the edge and rechrom
// values and the preceding three actions as repro), <out>/<site>/runs.json.gz
// (raw per-action digests), checkpoint screenshots of families with a visual
// finding, <out>/summary.json and <out>/report.html (aggregated over every
// site directory, so chunked runs share one report).

import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import { fileURLToPath, pathToFileURL } from "node:url";
import {
  sleep, pressKey, RechromDriver, EdgeDriver, decodePng, diffMask, pixelDiff, DEFAULT_EDGE,
} from "./browser_drivers.mjs";

const TOOLS = path.dirname(fileURLToPath(import.meta.url));
const FAMILIES = ["tap", "input", "scroll", "touch"];
// touch is opt-in (--families ...,touch): it turns on Edge touch emulation.
const DEFAULT_FAMILIES = ["tap", "input", "scroll"];

// ---------------------------------------------------------------- CLI

function parseArgs(argv) {
  const args = { width: 1280, height: 800, sites: null, families: DEFAULT_FAMILIES, fixturesOnly: false, seed: 1,
    edge: DEFAULT_EDGE, tapCap: 15, touchCap: 6, inputCap: 6, scrollerCap: 4, edgeRuns: 1, pixelThreshold: 0.01,
    recompare: false, reportOnly: false, list: false };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const next = () => argv[++i];
    if (a === "--rechrom") args.rechrom = next();
    else if (a === "--edge") args.edge = next();
    else if (a === "--sites") args.sites = next();
    else if (a === "--out") args.out = next();
    else if (a === "--families") args.families = next().split(",").filter(f => FAMILIES.includes(f));
    else if (a === "--fixtures-only") args.fixturesOnly = true;
    else if (a === "--seed") args.seed = Number(next());
    else if (a === "--tap-cap") args.tapCap = Number(next());
    else if (a === "--input-cap") args.inputCap = Number(next());
    else if (a === "--touch-cap") args.touchCap = Number(next());
    else if (a === "--scroller-cap") args.scrollerCap = Number(next());
    else if (a === "--edge-runs") args.edgeRuns = Math.max(1, Math.min(2, Number(next())));
    else if (a === "--pixel-threshold") args.pixelThreshold = Number(next());
    else if (a === "--width") args.width = Number(next());
    else if (a === "--height") args.height = Number(next());
    else if (a === "--recompare") args.recompare = true;
    else if (a === "--report-only") args.reportOnly = true;
    else if (a === "--list") args.list = true;
    else throw new Error(`unknown argument ${a}`);
  }
  if (!args.out && !args.list) {
    throw new Error("usage: interaction_stress.mjs --rechrom EXE --sites id,id|all|fixtures --out DIR [--families tap,input,scroll] [--fixtures-only] [--seed N]");
  }
  if (!args.sites) args.sites = args.fixturesOnly ? "fixtures" : "all";
  if (!args.rechrom && !args.recompare && !args.reportOnly && !args.list) throw new Error("--rechrom is required");
  return args;
}

function siteTable() {
  const journey = JSON.parse(fs.readFileSync(path.join(TOOLS, "site_journey_sites.json"), "utf8"));
  const extra = JSON.parse(fs.readFileSync(path.join(TOOLS, "interaction_stress_sites.json"), "utf8"));
  const fixtures = fs.readdirSync(path.join(TOOLS, "stress_fixtures")).filter(f => f.endsWith(".html")).sort()
    .map(f => ({ id: `fx-${f.replace(/\.html$/, "")}`, category: "fixture", fixture: true,
      url: pathToFileURL(path.join(TOOLS, "stress_fixtures", f)).href }));
  const seen = new Set();
  const live = [...journey, ...extra].filter(s => !seen.has(s.id) && seen.add(s.id));
  return { live, fixtures, all: [...live, ...fixtures] };
}

function selectSites(args) {
  const t = siteTable();
  if (args.fixturesOnly || args.sites === "fixtures") return t.fixtures;
  if (args.sites === "all") return t.all;
  if (args.sites === "live") return t.live;
  const ids = args.sites.split(",");
  const out = ids.map(id => t.all.find(s => s.id === id)).filter(Boolean);
  const unknown = ids.filter(id => !t.all.some(s => s.id === id));
  if (unknown.length) throw new Error(`unknown site id(s): ${unknown.join(", ")}`);
  return out;
}

// ---------------------------------------------------------------- page-side JS

// Installed after each load (window.__st).
//
// Plan keys (elements the plan acts on), from tools/site_journey.mjs:
//   `#id` for a stable id (goodId: generated-looking ids are left out), else
//   `tag|role|text#n` (text = aria-label or textContent..., n = index among
//   same tag+role+text in its scope). An element inside an open shadow root
//   is `hostKey >> innerKey`, inside a same-origin iframe `frameKey |> innerKey`.
// Observed keys (event targets, focus, :hover, hit tests) are cheap anchored
//   paths: the nearest goodId ancestor, then `tag:nth` per level, with the
//   same ` >> ` / ` |> ` scope prefixes.
const PAGE_LIB = String.raw`
(function () {
  if (window.__st) return;
  const VW = innerWidth, VH = innerHeight;
  const S = { log: [], moved: false, wheel: 0, scrolled: new Set(), selchg: false, cache: new Map() };
  const TYPES = ["pointerdown", "pointerup", "pointermove", "mousedown", "mouseup", "click", "dblclick", "auxclick",
    "contextmenu", "focusin", "focusout", "beforeinput", "input", "change", "keydown", "keyup", "select", "submit",
    "touchstart", "touchmove", "touchend", "touchcancel", "stprobe"];
  // The element's own window: Rechrom rejects a cross-realm getComputedStyle.
  function cssOf(e) { const w = (e.ownerDocument && e.ownerDocument.defaultView) || window; return w.getComputedStyle(e); }
  function rootOf(e) { try { return e.getRootNode(); } catch (_) { return document; } }
  function goodId(e) {
    const id = e.id;
    if (!id || typeof id !== "string" || id.length >= 40) return false;
    if (/[:\s>|]|\d{3,}|(^|[-_])(?=[0-9a-f]*\d)(?=[0-9a-f]*[a-f])[0-9a-f]{6,}($|[-_])/i.test(id)) return false;
    const r = rootOf(e);
    try { return !!r.getElementById && r.getElementById(id) === e; } catch (_) { return false; }
  }
  function norm(s) { return String(s == null ? "" : s).replace(/\s+/g, " ").trim().replace(/[|>]/g, "/").slice(0, 40); }
  function textOf(e) {
    const g = n => e.getAttribute(n);
    const btnValue = e.localName === "input" && /^(button|submit|reset)$/.test(e.type) ? e.value : "";
    return norm(g("aria-label") || btnValue || (e.isContentEditable ? "" : e.textContent) || g("title") ||
      g("placeholder") || g("name") || "");
  }
  function hostOf(e) {
    const r = rootOf(e);
    if (r && r.host) return [r.host, " >> "];
    const doc = e.ownerDocument;
    if (doc && doc !== document) {
      try { const f = doc.defaultView && doc.defaultView.frameElement; if (f) return [f, " |> "]; } catch (_) {}
    }
    return null;
  }
  function localKey(e) {
    if (goodId(e)) return "#" + e.id;
    const tag = e.localName, role = e.getAttribute("role") || "", text = textOf(e);
    let n = 0, list = [];
    try { list = rootOf(e).querySelectorAll(tag); } catch (_) {}
    for (const o of list) {
      if (o === e) break;
      if ((o.getAttribute("role") || "") === role && textOf(o) === text) n++;
    }
    return tag + "|" + role + "|" + text + "#" + n;
  }
  function key(e) {
    if (!e || e.nodeType !== 1) return null;
    const h = hostOf(e);
    return (h ? key(h[0]) + h[1] : "") + localKey(e);
  }
  function findLocal(scope, seg) {
    if (seg[0] === "#") {
      try { return scope.getElementById(seg.slice(1)); } catch (_) { return null; }
    }
    const m = /^([^|]*)\|([^|]*)\|(.*)#(\d+)$/.exec(seg);
    if (!m) return null;
    let n = Number(m[4]), list = [];
    try { list = scope.querySelectorAll(m[1]); } catch (_) { return null; }
    for (const o of list) {
      if ((o.getAttribute("role") || "") === m[2] && textOf(o) === m[3]) { if (n === 0) return o; n--; }
    }
    return null;
  }
  // Resolved elements are cached by key, so a key whose text changes while
  // the element is typed into keeps resolving to the same element.
  function find(k) {
    const c = S.cache.get(k);
    if (c && c.isConnected) return c;
    const parts = k.split(/( >> | \|> )/);
    let scope = document, e = null;
    for (let i = 0; i < parts.length; i += 2) {
      e = scope ? findLocal(scope, parts[i]) : null;
      if (!e) return null;
      const sep = parts[i + 1];
      if (sep === " >> ") scope = e.shadowRoot;
      else if (sep === " |> ") { try { scope = e.contentDocument; } catch (_) { scope = null; } }
    }
    if (e) S.cache.set(k, e);
    return e;
  }
  function pk(n) {
    if (n == null) return null;
    try {
      if (n.window === n) {
        if (n === window) return "window";
        return pk(n.frameElement) + " |> window";
      }
      if (n.nodeType === 9) {
        if (n === document) return "document";
        const f = n.defaultView && n.defaultView.frameElement;
        return (f ? pk(f) + " |> " : "?") + "document";
      }
      if (n.nodeType === 3) n = n.parentElement || n.parentNode;
      if (!n) return null;
      if (n.nodeType === 11) return n.host ? pk(n.host) + " >> #root" : "#fragment";
      if (n.nodeType !== 1) return "#node" + n.nodeType;
      const parts = [];
      let e = n;
      while (e) {
        if (goodId(e)) { parts.unshift("#" + e.id); break; }
        // nth-of-type: an extra sibling of another tag in one browser (an
        // injected banner, a clipboard helper) does not re-key the element.
        let i = 1;
        for (let s = e.previousElementSibling; s; s = s.previousElementSibling) if (s.localName === e.localName) i++;
        parts.unshift(e.parentNode && e.parentNode.nodeType === 1 ? e.localName + ":" + i : e.localName);
        e = e.parentElement;
      }
      if (!n.isConnected) parts.unshift("(detached)");
      const h = hostOf(n);
      return (h ? pk(h[0]) + h[1] : "") + parts.join(">");
    } catch (_) { return "?"; }
  }
  function frames() {
    const out = [];
    const visit = w => {
      out.push(w);
      let list = [];
      try { list = w.document.querySelectorAll("iframe,frame"); } catch (_) {}
      for (const f of list) { try { if (f.contentDocument && f.contentWindow) visit(f.contentWindow); } catch (_) {} }
    };
    visit(window);
    return out;
  }
  function navigates(a) {
    const h = a.getAttribute("href");
    if (h == null || /^\s*javascript:/i.test(h)) return false;
    if (a.target && a.target !== "_self") return true;
    try {
      const u = new URL(a.href, location.href), here = new URL(a.ownerDocument.location.href);
      u.hash = ""; here.hash = "";
      return u.href !== here.href;
    } catch (_) { return true; }
  }
  function rec(e) {
    S.calls = (S.calls || 0) + 1;
    if (e.type === "stprobe") return;
    try {
      if (e.type === "pointermove") { if (S.moved) return; S.moved = true; }
      if (e.type === "touchmove") { if (S.tmoved) return; S.tmoved = true; }
      const p = e.composedPath ? e.composedPath() : [];
      const t = p.length ? p[0] : e.target;
      const en = { t: e.type, k: pk(t), tr: e.isTrusted };
      if (typeof e.button === "number") { en.b = e.button; en.bs = e.buttons; en.d = e.detail; }
      if (typeof e.pointerType === "string" && e.pointerType !== "mouse") en.pt = e.pointerType;
      if (e.touches) en.n = e.touches.length;
      if (typeof e.key === "string") en.key = e.key;
      if (e.type === "input" || e.type === "beforeinput") en.it = e.inputType;
      // Submission and cross-document link navigation are blocked so the
      // page under test stays loaded; the event itself is still recorded.
      if (e.type === "submit") { e.preventDefault(); en.blocked = 1; }
      if ((e.type === "click" || e.type === "auxclick") && !e.defaultPrevented) {
        for (const n of p) {
          if (n && n.nodeType === 1 && (n.localName === "a" || n.localName === "area") && n.hasAttribute("href")) {
            if (navigates(n)) { e.preventDefault(); en.blocked = 1; }
            break;
          }
        }
      }
      if (S.log.length < 300) S.log.push(en);
    } catch (err) { S.err = String(err && err.stack || err).slice(0, 300); }
  }
  function onWheel() { S.wheel++; }
  function onScroll(e) { S.scrolled.add(e.target); }
  function onSel() { S.selchg = true; }
  function installWin(w) {
    try {
      if (w.__stRec) return;
      w.__stRec = true;
      if (w !== window) {
        // Child-frame listeners come from a script in the child's own realm
        // (as a page script's would) and forward to this recorder.
        w.__stSink = rec; w.__stWheel = onWheel; w.__stScroll = onScroll; w.__stSel = onSel;
        const doc = w.document, s = doc.createElement("script");
        // Listeners sit on the child document, not its window: the frozen
        // Rechrom build does not run a child window's capture listeners for
        // mouse events (Edge does), which would hide every other frame event.
        s.textContent = "(function(){var T=" + JSON.stringify(TYPES) + ";T.forEach(function(t){document.addEventListener(t,function(e){window.__stSink(e);},true);});" +
          "document.addEventListener('wheel',function(e){window.__stWheel(e);},{capture:true,passive:true});" +
          "document.addEventListener('scroll',function(e){window.__stScroll(e);},{capture:true,passive:true});" +
          "document.addEventListener('selectionchange',function(e){window.__stSel(e);},true);window.__stChild=true;})();";
        (doc.head || doc.documentElement).appendChild(s);
        s.remove();
        if (w.__stChild) return;
      }
      for (const t of TYPES) w.addEventListener(t, rec, true);
      w.addEventListener("wheel", onWheel, { capture: true, passive: true });
      w.addEventListener("scroll", onScroll, { capture: true, passive: true });
      w.document.addEventListener("selectionchange", onSel, true);
    } catch (_) {}
  }
  function installAll() { for (const w of frames()) installWin(w); }
  installAll();
  // Script navigation away (window.open, form.submit()) is neutralised in
  // both browsers, like submit events and link clicks; the call is logged.
  try {
    window.open = function () { S.log.push({ t: "window.open", k: null, tr: true }); return null; };
    HTMLFormElement.prototype.submit = function () { S.log.push({ t: "form.submit", k: pk(this), tr: true }); };
  } catch (_) {}
  function containsComposed(a, b) {
    for (let n = b; n; n = n.parentNode || n.host) if (n === a) return true;
    return false;
  }
  function frameOffset(e) {
    let x = 0, y = 0, doc = e.ownerDocument;
    while (doc && doc !== document) {
      let f = null;
      try { f = doc.defaultView.frameElement; } catch (_) {}
      if (!f) break;
      const r = f.getBoundingClientRect(), cs = cssOf(f);
      x += r.left + f.clientLeft + (parseFloat(cs.paddingLeft) || 0);
      y += r.top + f.clientTop + (parseFloat(cs.paddingTop) || 0);
      doc = f.ownerDocument;
    }
    return [x, y];
  }
  function deepHit(x, y) {
    if (typeof document.elementFromPoint !== "function") return "unsupported";
    let e = document.elementFromPoint(x, y), ox = 0, oy = 0;
    for (let i = 0; i < 10 && e; i++) {
      if (e.shadowRoot && typeof e.shadowRoot.elementFromPoint === "function") {
        const inner = e.shadowRoot.elementFromPoint(x - ox, y - oy);
        if (inner && inner !== e && containsComposed(e, inner)) { e = inner; continue; }
      }
      if (e.localName === "iframe" || e.localName === "frame") {
        let cd = null;
        try { cd = e.contentDocument; } catch (_) {}
        if (cd) {
          const r = e.getBoundingClientRect(), cs = cssOf(e);
          ox += r.left + e.clientLeft + (parseFloat(cs.paddingLeft) || 0);
          oy += r.top + e.clientTop + (parseFloat(cs.paddingTop) || 0);
          const inner = cd.elementFromPoint(x - ox, y - oy);
          if (inner) { e = inner; continue; }
        }
      }
      break;
    }
    return e;
  }
  function deepActive() {
    let a = document.activeElement;
    for (let i = 0; i < 10 && a; i++) {
      if (a.shadowRoot && a.shadowRoot.activeElement) { a = a.shadowRoot.activeElement; continue; }
      if (a.localName === "iframe" || a.localName === "frame") {
        let cd = null;
        try { cd = a.contentDocument; } catch (_) {}
        if (cd && cd.activeElement && cd.activeElement !== cd.body) { a = cd.activeElement; continue; }
      }
      break;
    }
    return a;
  }
  function deepHover() {
    let doc = document, last = null;
    for (let i = 0; i < 10; i++) {
      let h;
      try { h = doc.querySelectorAll(":hover"); } catch (_) { return "unsupported"; }
      if (!h.length) break;
      last = h[h.length - 1];
      if (last.shadowRoot) {
        let inner = null;
        try { const l = last.shadowRoot.querySelectorAll(":hover"); inner = l.length ? l[l.length - 1] : null; } catch (_) {}
        if (inner) last = inner;
      }
      if (last.localName === "iframe" || last.localName === "frame") {
        let cd = null;
        try { cd = last.contentDocument; } catch (_) {}
        if (cd) { doc = cd; continue; }
      }
      break;
    }
    return last;
  }
  function winState() {
    const se = document.scrollingElement || document.documentElement;
    return [Math.round(scrollX), Math.round(scrollY), Math.max(0, se.scrollWidth - se.clientWidth),
      Math.max(0, se.scrollHeight - se.clientHeight)];
  }
  function visible(e) {
    const r = e.getBoundingClientRect();
    if (r.width < 8 || r.height < 8) return false;
    if (typeof e.checkVisibility === "function") {
      try { return e.checkVisibility({ visibilityProperty: true, opacityProperty: true }); } catch (_) {}
    }
    const cs = cssOf(e);
    return cs.display !== "none" && cs.visibility !== "hidden" && cs.opacity !== "0";
  }
  function scopes() {
    const out = [];
    const visit = root => {
      out.push(root);
      for (const e of root.querySelectorAll("*")) {
        if (e.shadowRoot) visit(e.shadowRoot);
        if (e.localName === "iframe" || e.localName === "frame") {
          try { const d = e.contentDocument; if (d && d.documentElement) visit(d); } catch (_) {}
        }
      }
    };
    visit(document);
    return out;
  }
  function docTop(e) { const r = e.getBoundingClientRect(); return Math.round(r.top + frameOffset(e)[1] + scrollY); }
  const TAP_SEL = "button,[role=button],[role=tab],[role=switch],[role=menuitem],[role=checkbox],summary,label," +
    "input[type=button],input[type=submit],input[type=reset]";
  const INPUT_SEL = "input,textarea,select,[contenteditable]";
  function inputKind(e) {
    if (e.isContentEditable && e.localName !== "input" && e.localName !== "textarea") {
      return e.parentElement && e.parentElement.isContentEditable ? null : "editable";
    }
    if (e.localName === "textarea") return "textarea";
    if (e.localName === "select") return e.multiple ? null : "select";
    if (e.localName !== "input") return null;
    const t = e.type;
    if (/^(text|search|email|url|tel|password)$/.test(t)) return "text";
    if (t === "checkbox" || t === "radio" || t === "number" || t === "range") return t;
    return null;
  }
  function inventory() {
    const tap = [], input = [], scrollers = [], iframes = [], below = [];
    const seen = new Set();
    for (const root of scopes()) {
      for (const e of root.querySelectorAll(TAP_SEL)) {
        if (!visible(e)) continue;
        const k = key(e);
        if (!k || seen.has(k)) continue;
        seen.add(k);
        tap.push({ key: k, tag: e.localName, label: textOf(e), y: docTop(e), disabled: !!e.disabled });
      }
      for (const e of root.querySelectorAll(INPUT_SEL)) {
        const kind = inputKind(e);
        if (!kind || !visible(e)) continue;
        const k = key(e);
        if (!k || seen.has(k)) continue;
        seen.add(k);
        input.push({ key: k, kind, tag: e.localName, label: textOf(e), disabled: !!e.disabled, readOnly: !!e.readOnly });
      }
      for (const e of root.querySelectorAll("*")) {
        if (e === document.documentElement || e === document.body) continue;
        const ch = e.clientHeight, cw = e.clientWidth;
        const yOver = e.scrollHeight > ch + 10, xOver = e.scrollWidth > cw + 10;
        if (!yOver && !xOver) continue;
        if (ch < 40 || cw < 60) continue;
        const cs = cssOf(e);
        const yScroll = yOver && /auto|scroll/.test(cs.overflowY), xScroll = xOver && /auto|scroll/.test(cs.overflowX);
        if (!yScroll && !xScroll) continue;
        if (!visible(e)) continue;
        const k = key(e);
        if (!k) continue;
        scrollers.push({ key: k, dir: yScroll ? "y" : "x", range: yScroll ? e.scrollHeight - ch : e.scrollWidth - cw,
          tag: e.localName, label: textOf(e) });
      }
    }
    // Links fill the tap budget on pages with few buttons (navigation is
    // blocked by the recorder).
    const links = [];
    for (const e of document.querySelectorAll("a[href]")) {
      if (links.length >= 80) break;
      if (!norm(e.textContent) || !visible(e)) continue;
      const k = key(e);
      if (!k || seen.has(k)) continue;
      seen.add(k);
      links.push({ key: k, tag: "a", label: textOf(e), y: docTop(e) });
    }
    for (const f of document.querySelectorAll("iframe")) {
      const r = f.getBoundingClientRect();
      if (r.width >= 100 && r.height >= 100 && visible(f)) iframes.push({ key: key(f), label: textOf(f) });
    }
    const de = document.documentElement;
    const sh = Math.max(de.scrollHeight, document.body ? document.body.scrollHeight : 0);
    for (const e of document.querySelectorAll("a[href]," + TAP_SEL)) {
      if (below.length >= 60) break;
      const y = docTop(e);
      if (y < VH * 1.2 || y > sh - 100 || !visible(e)) continue;
      below.push({ key: key(e), tag: e.localName, label: textOf(e), y });
    }
    return { tap, links, input, scrollers, iframes, below, scrollbar: innerWidth - de.clientWidth,
      scrollHeight: sh, viewport: [VW, VH], href: location.href };
  }
  function prepare(k, block) {
    const e = find(k);
    if (!e) return { found: false };
    if (typeof e.scrollIntoView === "function") {
      try { e.scrollIntoView({ block: block || "center", inline: "nearest", behavior: "instant" }); }
      catch (_) { e.scrollIntoView(); }
    } else {
      const r = e.getBoundingClientRect(), o = frameOffset(e);
      window.scrollTo(scrollX, Math.max(0, scrollY + r.top + o[1] + r.height / 2 - VH / 2));
    }
    return { found: true };
  }
  function point(k, at) {
    const e = find(k);
    if (!e) return { found: false };
    const r = e.getBoundingClientRect(), o = frameOffset(e);
    const L = r.left + o[0], T = r.top + o[1], W = r.width, H = r.height;
    const cs = cssOf(e);
    // Border widths from the computed style, not clientLeft/clientTop:
    // Chromium after the pinned revision reports a text field's client box
    // without its inline padding (InputClientRectWithoutInlinePadding), which
    // would count the padding twice in one browser and not the other.
    const bl = parseFloat(cs.borderLeftWidth) || 0, br = parseFloat(cs.borderRightWidth) || 0, bt = parseFloat(cs.borderTopWidth) || 0;
    const pl = (parseFloat(cs.paddingLeft) || 0) + bl, pr = (parseFloat(cs.paddingRight) || 0) + br;
    const pt = (parseFloat(cs.paddingTop) || 0) + bt;
    const multi = e.localName === "textarea" || e.isContentEditable;
    let x = L + W / 2, y = T + H / 2;
    if (at === "tl") { x = Math.ceil(L + 1); y = Math.ceil(T + 1); }
    else if (at === "tr") { x = Math.floor(L + W - 2); y = Math.ceil(T + 1); }
    else if (at === "bl") { x = Math.ceil(L + 1); y = Math.floor(T + H - 2); }
    else if (at === "br") { x = Math.floor(L + W - 2); y = Math.floor(T + H - 2); }
    else if (at === "start") { x = L + pl + 2; y = multi ? T + pt + 8 : T + H / 2; }
    else if (at === "end") { x = L + W - pr - 3; y = multi ? T + H - pt - 8 : T + H / 2; }
    else if (at === "thumb") {
      const min = Number(e.min || 0), max = Number(e.max || 100), v = Number(e.value);
      const f = max > min ? (v - min) / (max - min) : 0;
      x = L + 8 + f * (W - 16);
    }
    x = Math.round(x); y = Math.round(y);
    const inView = W > 0 && H > 0 && x >= 0 && y >= 0 && x < VW && y < VH;
    let hit = null, rel = null;
    if (inView) {
      const h = deepHit(x, y);
      if (h === "unsupported") hit = "unsupported";
      else if (h) {
        hit = pk(h);
        rel = h === e ? "self" : containsComposed(e, h) ? "inside" : containsComposed(h, e) ? "ancestor" : "other";
      }
    }
    return { found: true, x, y, inView, hit, rel, self: pk(e), rect: [Math.round(L), Math.round(T), Math.round(W), Math.round(H)],
      win: winState() };
  }
  function ctl(e) {
    if (!e) return { found: false };
    const v = { found: true };
    if (e.localName === "input" || e.localName === "textarea" || e.localName === "select") v.v = String(e.value).slice(0, 80);
    try { if (typeof e.selectionStart === "number") { v.s = e.selectionStart; v.e = e.selectionEnd; } } catch (_) {}
    if (e.localName === "input" && (e.type === "checkbox" || e.type === "radio")) v.c = e.checked;
    if (e.localName === "select") v.si = e.selectedIndex;
    if (e.isContentEditable && e.localName !== "input" && e.localName !== "textarea") {
      v.txt = String(e.textContent).replace(/\s+/g, " ").trim().slice(0, 80);
      try {
        const w = e.ownerDocument.defaultView, s = (rootOf(e).getSelection && rootOf(e).getSelection()) || w.getSelection();
        if (s && s.rangeCount && containsComposed(e, s.anchorNode)) {
          v.sel = [String(s).slice(0, 40), s.anchorOffset, s.focusOffset, s.isCollapsed];
        }
      } catch (_) {}
    }
    for (const a of ["aria-expanded", "aria-pressed", "aria-checked", "aria-selected"]) {
      const x = e.getAttribute(a);
      if (x !== null) v[a.slice(5)] = x;
    }
    if (e.localName === "summary" && e.parentElement && e.parentElement.localName === "details") v.open = e.parentElement.open;
    return v;
  }
  function sig() {
    const q = s => { try { return document.querySelectorAll(s).length; } catch (_) { return -1; } };
    // The full URL: a hash change (an SPA route or overlay) is undone by reload.
    return [location.href, q("dialog[open]"), q("[aria-expanded=true]"), q("details[open]"),
      q(":popover-open"), q("[aria-modal=true]")].join("|");
  }
  function obs(o) {
    installAll();
    // Recorder health: a synthetic event must reach the window capture
    // listener; synth 0 means the page lost the recorder's window listeners.
    const before = S.calls || 0;
    try { document.documentElement.dispatchEvent(new CustomEvent("stprobe", { bubbles: true })); } catch (_) {}
    const r = { ev: S.log.splice(0, S.log.length), sel: S.selchg, wheel: S.wheel, sc: {}, rc: before, synth: (S.calls || 0) - before, re: S.err || null };
    for (const t of S.scrolled) {
      try {
        if (t.nodeType === 9) { const w = t.defaultView; r.sc[pk(t)] = [Math.round(w.scrollX), Math.round(w.scrollY)]; }
        else if (t.nodeType === 1) r.sc[pk(t)] = [Math.round(t.scrollLeft), Math.round(t.scrollTop)];
      } catch (_) {}
    }
    S.scrolled.clear(); S.moved = false; S.tmoved = false; S.selchg = false; S.wheel = 0;
    r.active = pk(deepActive());
    r.win = winState();
    const h = deepHover();
    r.hover = h === "unsupported" ? h : pk(h);
    r.href = location.href;
    r.sh = document.documentElement.scrollHeight;
    if (o.touched) { const e = find(o.touched); r.t = ctl(e); if (e) r.self = pk(e); }
    r.scr = {};
    for (const k of o.scrollers || []) {
      const e = find(k);
      r.scr[k] = e ? [Math.round(e.scrollLeft), Math.round(e.scrollTop), e.scrollWidth - e.clientWidth, e.scrollHeight - e.clientHeight] : null;
    }
    r.sig = sig();
    return r;
  }
  function focusKey(k) { const e = find(k); if (!e) return false; e.focus(); return true; }
  // Blurs the deepest focused element (inside shadow roots and frames) and
  // then the document's: Rechrom's host.blur() leaves a focused shadow
  // descendant focused.
  function blur() {
    const d = deepActive();
    if (d && d.blur) d.blur();
    const a = document.activeElement;
    if (a && a !== d && a.blur) a.blur();
    return true;
  }
  function env() {
    const mq = q => { try { return matchMedia(q).matches; } catch (_) { return null; } };
    return { maxTouchPoints: navigator.maxTouchPoints, ontouchstart: "ontouchstart" in window,
      anyPointerCoarse: mq("(any-pointer: coarse)"), pointerCoarse: mq("(pointer: coarse)"), hoverNone: mq("(hover: none)") };
  }
  function drain() { S.log.length = 0; S.scrolled.clear(); S.moved = false; S.tmoved = false; S.selchg = false; S.wheel = 0; return true; }
  window.__st = { env, drain, key, find, inventory, prepare, point, obs, sig, winState, focusKey, blur,
    scrollTo: (x, y) => { window.scrollTo({ left: x, top: y, behavior: "instant" }); return winState(); } };
})()`;

// ---------------------------------------------------------------- browser session

class Hang extends Error {}
class Crash extends Error {}
class TouchUnsupported extends Error {}

function withDeadline(promise, ms, what) {
  let timer;
  return Promise.race([
    promise,
    new Promise((_, reject) => { timer = setTimeout(() => reject(new Hang(`hang: ${what} > ${ms} ms`)), ms); }),
  ]).finally(() => clearTimeout(timer));
}

function classify(d, e) {
  if (e instanceof Hang || e instanceof Crash) return e;
  if (d.crashed()) return new Crash(`process exited ${JSON.stringify(d.exitInfo())}`);
  const stopped = /Page \d+\/\d+ stopped[^\n]*/.exec(String(e?.message));
  if (stopped) return new Crash(`page stopped: ${stopped[0].slice(0, 300)}`);
  if (/CDP connection closed|Runtime\.evaluate timeout|captureScreenshot timeout|dispatch\w* timeout/i.test(String(e?.message))) {
    return new Hang(`hang: ${e.message}`);
  }
  return null;
}

// One browser process with the page under test. Every call has a deadline;
// a hang or crash is thrown as Hang/Crash.
class Session {
  constructor(kind, label, args, siteDir, url) {
    Object.assign(this, { kind, label, args, siteDir, url });
    this.d = null;
    this.mouse = [0, 0];
    this.panics = [];
  }
  make() {
    const { kind, args, siteDir, label } = this;
    return kind === "rechrom"
      ? new RechromDriver(path.resolve(args.rechrom), args.width, args.height, siteDir, label, { cdpTimeoutMs: 25000 })
      : new EdgeDriver(args.edge, args.width, args.height, siteDir, label, { disableSmoothScrolling: true, collectErrors: false });
  }
  async launch() {
    this.d = this.make();
    try { await this.d.launch(); } catch (e) {
      process.stderr.write(` [${this.label} launch retry: ${e.message}]`);
      await this.d.close();
      await sleep(2000);
      this.d = this.make();
      await this.d.launch();
    }
    this.mouse = [0, 0];
  }
  async close() {
    if (!this.d) return;
    this.collectPanics();
    const d = this.d;
    this.d = null;
    await d.close();
  }
  async relaunch() {
    try { await this.close(); } catch {}
    await this.launch();
  }
  collectPanics() {
    if (this.kind !== "rechrom" || !this.d) return [];
    // Panics and terminal PageErrors only; a non-terminal PageError is a page
    // script exception (reported by Edge too, as Runtime.exceptionThrown).
    const p = this.d.takeErrors().filter(e => e.source === "stderr" &&
      (/panic|BorrowMutError|already borrowed/.test(e.text) || /"terminal":true/.test(e.text))).map(e => e.text);
    this.panics.push(...p);
    return p;
  }
  // 5 s per evaluate (a hang); 20 s while a page loads, where a slow script
  // engine is a performance gap rather than an interaction hang.
  async ev(expr, ms = this.loading ? 20000 : 5000) {
    const d = this.d;
    try { return await withDeadline(d.evaluate(expr), ms, "evaluate"); } catch (e) {
      const c = classify(d, e);
      if (c) throw c;
      // One retry: Rechrom's transport can fail an evaluate during a
      // navigation or frame swap.
      await sleep(200);
      try { return await withDeadline(d.evaluate(expr), ms, "evaluate"); } catch (e2) {
        throw classify(d, e2) || e2;
      }
    }
  }
  async input(fn, what) {
    const d = this.d;
    try { return await withDeadline(fn(d), 12000, what); } catch (e) { throw classify(d, e) || e; }
  }
  async ensureLib() {
    let ok = false;
    try { ok = await this.ev("!!window.__st"); } catch (e) { if (e instanceof Hang || e instanceof Crash) throw e; }
    if (!ok) {
      try { await withDeadline(this.d.run(PAGE_LIB), this.loading ? 20000 : 8000, "install"); } catch (e) { throw classify(this.d, e) || e; }
    }
    return !ok;
  }
  // Load, network quiet (resource entries stable 500 ms, cap 4 s), fonts (cap
  // 1 s), scroll stable, then the page library (as tools/site_journey.mjs).
  async load() {
    this.loading = true;
    try { return await this.loadSteps(); } finally { this.loading = false; }
  }
  async loadSteps() {
    const d = this.d;
    const start = Date.now();
    try { await d.run("window.__stNav=1"); } catch {}
    await this.move(0, 0);
    await this.input(dd => dd.navigate(this.url), "navigate");
    // Up to 30 s for the commit, then at most 8 s more for readyState
    // "complete" (a document whose load never completes would otherwise make
    // every undo-reload cost the full 30 s).
    let committed = false, loaded = false, committedAt = 0;
    while (Date.now() - start < 30000 && !(committed && Date.now() - committedAt > 8000)) {
      if (d.crashed()) throw new Crash("process exited during load");
      try {
        const s = await withDeadline(d.evaluate("[window.__stNav===undefined, document.readyState, location.href]"), 20000, "load poll");
        if (s[0] && s[2] !== "about:blank" && !committed) { committed = true; committedAt = Date.now(); }
        if (committed && s[1] === "complete") { loaded = true; break; }
      } catch (e) {
        const c = classify(d, e);
        if (c) throw c;
        // A terminal PageError (panic) stops the page without ending the process.
        if (this.collectPanics().length) throw new Crash(`page stopped during load: ${this.panics[this.panics.length - 1].slice(0, 300)}`);
      }
      await sleep(150);
    }
    if (!committed) throw new Error("navigation did not commit within 30 s");
    let prev = -1, since = Date.now();
    const quiet = Date.now() + 4000;
    while (Date.now() < quiet) {
      let n = -2;
      try { n = await this.ev("performance.getEntriesByType ? performance.getEntriesByType('resource').length : 0"); } catch (e) {
        if (e instanceof Hang || e instanceof Crash) throw e;
      }
      if (n !== prev) { prev = n; since = Date.now(); } else if (Date.now() - since >= 500) break;
      await sleep(100);
    }
    const fonts = Date.now() + 1000;
    while (Date.now() < fonts) {
      let s = "n/a";
      try { s = await this.ev("document.fonts ? document.fonts.status : 'n/a'"); } catch {}
      if (s !== "loading") break;
      await sleep(100);
    }
    await this.settle(1500);
    await this.ensureLib();
    this.loadMs = Date.now() - start;
    return { loadMs: this.loadMs, loadTimeout: !loaded };
  }
  // Scroll position and height stable over two polls (cap maxMs).
  async settle(maxMs = 1500) {
    await sleep(120);
    let previous = null;
    const deadline = Date.now() + maxMs;
    while (Date.now() < deadline) {
      const s = await this.ev("[scrollX,scrollY,document.documentElement.scrollHeight].join()");
      if (s === previous) break;
      previous = s;
      await sleep(120);
    }
  }
  async move(x, y) { this.mouse = [x, y]; await this.input(d => d.mouse("mouseMoved", x, y), "mouseMoved"); }
  async down(x, y, button = "left", count = 1) { await this.input(d => d.mouse("mousePressed", x, y, button, count), "mousePressed"); }
  async up(x, y, button = "left", count = 1) { await this.input(d => d.mouse("mouseReleased", x, y, button, count), "mouseReleased"); }
  async click(x, y, button = "left", count = 1) { await this.down(x, y, button, count); await sleep(40); await this.up(x, y, button, count); }
  async key(spec, n = 1) { for (let i = 0; i < n; i++) await this.input(d => pressKey(d, spec), `key ${spec}`); }
  async type(text) {
    for (const ch of text) { await this.input(d => pressKey(d, ch), "type"); await sleep(10); }
  }
  async wheel(x, y, dx, dy) { await this.input(d => d.wheel(x, y, dx, dy), "wheel"); }
  async touch(type, points = []) {
    try { await this.input(d => d.touch(type, points), `touch ${type}`); } catch (e) {
      if (!(e instanceof Hang || e instanceof Crash) &&
          /unknown|unsupported|not (implemented|supported|found)|no such|unrecognized/i.test(String(e.message))) {
        throw new TouchUnsupported(String(e.message).slice(0, 200));
      }
      throw e;
    }
  }
  async tap(x, y, holdMs = 50) { await this.touch("touchStart", [{ x, y }]); await sleep(holdMs); await this.touch("touchEnd", []); }
  async screenshot() { return await this.input(d => d.screenshot(), "screenshot"); }
}

// ---------------------------------------------------------------- plan

function rng(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
function hashStr(s) { let h = 2166136261; for (const c of s) h = Math.imul(h ^ c.charCodeAt(0), 16777619); return h >>> 0; }

// Seeded choice of `cap` items, returned in their original (document) order.
function pick(list, cap, rand) {
  if (list.length <= cap) return list.slice();
  const idx = list.map((_, i) => i);
  for (let i = idx.length - 1; i > 0; i--) { const j = Math.floor(rand() * (i + 1)); [idx[i], idx[j]] = [idx[j], idx[i]]; }
  return idx.slice(0, cap).sort((a, b) => a - b).map(i => list[i]);
}

const lbl = t => `${t.tag}${t.label ? ` "${t.label.slice(0, 30)}"` : ""}`;

function buildPlan(inv, args, siteId) {
  const rand = rng(args.seed ^ hashStr(siteId));
  const plan = { tap: [], input: [], scroll: [], touch: [], inventory: {
    tap: inv.tap.length, input: inv.input.length, scrollers: inv.scrollers.length, iframes: inv.iframes.length,
    scrollbar: inv.scrollbar, scrollHeight: inv.scrollHeight } };
  const scrollable = inv.scrollHeight > inv.viewport[1] + 50;
  // TAP: each action is undone (Escape, else reload) before the next.
  const tapTargets = pick(inv.tap, args.tapCap, rand);
  if (tapTargets.length < args.tapCap) tapTargets.push(...pick(inv.links || [], args.tapCap - tapTargets.length, rand));
  for (const t of tapTargets) {
    const k = t.key, L = lbl(t);
    const actions = [];
    for (const at of ["center", "tl", "tr", "bl", "br"]) actions.push({ op: "tap", kind: at === "center" ? "click" : `corner-${at}`, key: k, at, mode: "click", desc: `click ${at} of ${L}` });
    actions.push({ op: "tap", kind: "dblclick", key: k, at: "center", mode: "dbl", desc: `double-click ${L}` });
    actions.push({ op: "tap", kind: "two-clicks-40ms", key: k, at: "center", mode: "twice", desc: `two clicks 40 ms apart on ${L}` });
    actions.push({ op: "tap", kind: "cancelled-click", key: k, at: "center", mode: "cancel", desc: `press ${L}, move 30px outside, release` });
    actions.push({ op: "tap", kind: "right-click", key: k, at: "center", mode: "right", desc: `right-click ${L}` });
    if (scrollable) actions.push({ op: "tapAfterScroll", kind: "click-after-wheel", key: k, desc: `wheel ${L} to ~20px above the viewport bottom, click at once` });
    for (const a of actions) { a.undo = true; a.touched = k; }
    plan.tap.push({ key: k, label: L, actions });
  }
  // INPUT: round-robin over control kinds so a capped plan covers each kind.
  const order = ["text", "textarea", "editable", "checkbox", "radio", "select", "number", "range"];
  const byKind = new Map(order.map(k => [k, []]));
  for (const c of inv.input) byKind.get(c.kind)?.push(c);
  for (const [k, list] of byKind) byKind.set(k, pick(list, list.length, rand));
  const chosen = [];
  for (let round = 0; chosen.length < args.inputCap; round++) {
    let added = false;
    for (const k of order) {
      const list = byKind.get(k);
      if (round < list.length && chosen.length < args.inputCap) { chosen.push(list[round]); added = true; }
    }
    if (!added) break;
  }
  for (const c of chosen) {
    const k = c.key, L = `${c.kind} ${lbl(c)}`;
    const A = (op, kind, desc, extra = {}) => ({ op, kind, key: k, touched: k, desc: `${desc} (${L})`, ...extra });
    let actions;
    if (c.kind === "text" || c.kind === "textarea" || c.kind === "editable") {
      actions = [
        A("tap", "click+type", "click centre, type 'alpha beta gamma'", { at: "center", mode: "click", then: { type: "alpha beta gamma" } }),
        A("tap", "caret-start", "click near text start", { at: "start", mode: "click" }),
        A("tap", "caret-middle", "click middle", { at: "center", mode: "click" }),
        A("tap", "caret-end", "click near text end", { at: "end", mode: "click" }),
        A("type", "type", "type ' delta'", { text: " delta" }),
        A("key", "ctrl-a", "Ctrl+A", { spec: "Ctrl+a" }),
        A("key", "backspace", "Backspace", { spec: "Backspace" }),
        A("type", "retype", "type 'one two three'", { text: "one two three" }),
        A("key", "arrowleft-3", "ArrowLeft x3", { spec: "ArrowLeft", n: 3 }),
        A("key", "shift-arrowleft-2", "Shift+ArrowLeft x2", { spec: "Shift+ArrowLeft", n: 2 }),
        A("key", "home", "Home", { spec: "Home" }),
        A("key", "end", "End", { spec: "End" }),
        A("tap", "word-dblclick", "double-click a word", { at: "start", mode: "dbl", dx: 14 }),
        A("key", "enter", "Enter", { spec: "Enter" }),
        A("key", "tab-out", "Tab out", { spec: "Tab" }),
      ];
    } else if (c.kind === "number") {
      actions = [
        A("tap", "click+type", "click centre, type '12'", { at: "center", mode: "click", then: { type: "12" } }),
        A("key", "arrowup", "ArrowUp", { spec: "ArrowUp" }),
        A("key", "arrowdown-2", "ArrowDown x2", { spec: "ArrowDown", n: 2 }),
        A("key", "ctrl-a", "Ctrl+A", { spec: "Ctrl+a" }),
        A("key", "backspace", "Backspace", { spec: "Backspace" }),
        A("key", "tab-out", "Tab out", { spec: "Tab" }),
      ];
    } else if (c.kind === "checkbox" || c.kind === "radio") {
      actions = [
        A("tap", "click", "click", { at: "center", mode: "click" }),
        A("key", "space", "Space", { spec: "Space" }),
        A("tap", "dblclick", "double-click", { at: "center", mode: "dbl" }),
        A("key", "tab-out", "Tab out", { spec: "Tab" }),
      ];
    } else if (c.kind === "select") {
      actions = [
        A("focus", "focus", "focus (script)"),
        A("key", "arrowdown", "ArrowDown", { spec: "ArrowDown" }),
        A("key", "arrowdown", "ArrowDown", { spec: "ArrowDown" }),
        A("tap", "click", "click (opens the picker)", { at: "center", mode: "click" }),
        A("key", "escape", "Escape", { spec: "Escape" }),
        A("key", "tab-out", "Tab out", { spec: "Tab" }),
      ];
    } else if (c.kind === "range") {
      actions = [
        A("drag", "drag-thumb", "drag the thumb 40px right", { dx: 40 }),
        A("key", "arrowright", "ArrowRight", { spec: "ArrowRight" }),
        A("key", "tab-out", "Tab out", { spec: "Tab" }),
      ];
    }
    if (actions) plan.input.push({ key: k, label: L, kind: c.kind, actions, undoAfter: true });
  }
  // SCROLL: cumulative, no undo; setups put each step at a known start.
  const S = plan.scroll;
  const W = inv.viewport[0], H = inv.viewport[1];
  const unit = (label, actions) => S.push({ key: null, label, actions });
  if (scrollable) {
    unit("wheel burst", [{ op: "wheel", kind: "burst-20x100", setup: [{ op: "scrollTo", y: 0 }], at: [W / 2, H / 2], dy: 100, n: 20, desc: "wheel burst 20 x 100px, no waits" }]);
    unit("wheel reversal", [{ op: "wheel", kind: "reversal-5+5", at: [W / 2, H / 2], dy: 100, n: 5, reverse: true, desc: "wheel 5 down then 5 up, no waits" }]);
    const keys = [["End", "end"], ["Home", "home"], ["PageDown", "pagedown"], ["Space", "space"], ["ArrowDown", "arrowdown"]];
    unit("keyboard scroll", keys.map(([spec, kind], i) => ({ op: "key", kind: `key-${kind}`, spec, scrollKey: true,
      setup: i === 0 ? [{ op: "scrollTo", y: 0 }, { op: "blur" }] : [], desc: `${spec} on the body` })));
  }
  for (const s of pick(inv.scrollers, args.scrollerCap, rand)) {
    const n = Math.max(1, Math.min(20, Math.ceil(s.range / 150)));
    const dx = s.dir === "x" ? 150 : 0, dy = s.dir === "y" ? 150 : 0;
    const L = `${s.dir}-scroller ${lbl(s)}`;
    unit(L, [
      { op: "wheel", kind: "nested-to-end", key: s.key, scroller: true, setup: [{ op: "prepare", key: s.key }], dx, dy, n, desc: `wheel inside ${L} ${n} x 150px (to its end)` },
      { op: "wheel", kind: "nested-chain", key: s.key, scroller: true, dx, dy, n: 3, desc: `wheel 3 more inside ${L} (chaining)` },
    ]);
  }
  if (inv.iframes.length) {
    const f = inv.iframes[0];
    unit(`iframe ${lbl(f)}`, [{ op: "wheel", kind: "over-iframe", key: f.key, setup: [{ op: "prepare", key: f.key }], dy: 200, n: 3, desc: `wheel 3 x 200px over iframe ${lbl(f)}` }]);
  }
  if (scrollable && inv.scrollbar > 0) {
    unit("root scrollbar", [
      { op: "sbDrag", kind: "scrollbar-thumb-drag", setup: [{ op: "scrollTo", y: 0 }], sbw: inv.scrollbar, dy: 200, desc: "drag the root scrollbar thumb 200px down" },
      { op: "sbTrack", kind: "scrollbar-track-click", sbw: inv.scrollbar, desc: "click the root scrollbar track near the bottom" },
    ]);
  }
  if (scrollable && inv.below.length) {
    const t = pick(inv.below, 1, rand)[0];
    unit(`hover after scroll ${lbl(t)}`, [
      { op: "hoverAfterScroll", kind: "hover-after-wheel", key: t.key, setup: [{ op: "scrollTo", y: 0 }], desc: `wheel ${lbl(t)} to mid-viewport, move the mouse onto it at once` },
      { op: "clickNow", kind: "click-after-hover", key: t.key, desc: `click ${lbl(t)} at once (no settle)` },
    ]);
  }
  // TOUCH (opt-in): taps, a 600 ms hold and a double tap per target (each
  // undone), then a 300px touch-drag scroll of the page and of a scroller.
  for (const t of pick(inv.tap, args.touchCap, rand)) {
    const k = t.key, L = lbl(t);
    const actions = [
      { op: "touch", kind: "touch-tap", key: k, mode: "tap", desc: `touch tap ${L}` },
      { op: "touch", kind: "touch-hold-600ms", key: k, mode: "hold", desc: `touch hold 600 ms on ${L}` },
      { op: "touch", kind: "touch-double-tap", key: k, mode: "double", desc: `touch double tap ${L}` },
    ];
    for (const a of actions) { a.undo = true; a.touched = k; }
    plan.touch.push({ key: k, label: L, actions });
  }
  if (scrollable) {
    plan.touch.push({ key: null, label: "touch drag page", actions: [
      { op: "touchDrag", kind: "touch-drag-page", setup: [{ op: "scrollTo", y: 0 }], at: [W / 2, Math.round(H * 0.75)], dy: -300, desc: "touch-drag the page 300px up (scroll down)" }] });
  }
  const ys = inv.scrollers.find(s => s.dir === "y");
  if (ys) {
    plan.touch.push({ key: ys.key, label: `touch drag scroller ${lbl(ys)}`, actions: [
      { op: "touchDrag", kind: "touch-drag-scroller", key: ys.key, scroller: true, setup: [{ op: "prepare", key: ys.key }], dy: -120, desc: `touch-drag inside y-scroller ${lbl(ys)} 120px up` }] });
  }
  // Action ids, family and the repro chain (the three preceding actions).
  for (const fam of FAMILIES) {
    let prev = [];
    plan[fam].forEach((u, ui) => u.actions.forEach((a, ai) => {
      a.id = `${fam}.${ui}.${ai}`;
      a.fam = fam;
      a.repro = prev.slice(-3);
      prev.push(a.desc);
    }));
  }
  return plan;
}

// ---------------------------------------------------------------- execution

const J = v => JSON.stringify(v);

async function runSetup(s, steps) {
  for (const st of steps || []) {
    if (st.op === "scrollTo") {
      // Let the programmatic scroll reach the compositor before the action's
      // own input: otherwise a wheel sent at once races the commit of the
      // new offset in both browsers (the delta clamps against the old
      // offset), which is not what these actions test.
      await s.ev(`__st.scrollTo(0, ${st.y})`);
      await s.settle(300);
    }
    else if (st.op === "blur") await s.ev("__st.blur()");
    else if (st.op === "prepare") {
      const p = await s.ev(`__st.prepare(${J(st.key)}, "center")`);
      if (!p.found) return false;
      await s.settle(800);
    }
  }
  return true;
}

async function observe(s, a, extra = {}) {
  const o = { touched: a.touched || null, scrollers: a.scroller ? [a.key] : [] };
  let r = await s.ev(`window.__st ? __st.obs(${J(o)}) : null`);
  if (r === null) {
    // The library is gone: the document was replaced (a navigation the
    // recorder could not block). Events of this action are lost.
    await s.ensureLib();
    r = await s.ev(`__st.obs(${J(o)})`);
    r.navigated = true;
  }
  return { ...r, ...extra };
}

async function doMouse(s, p, a) {
  const { x, y } = p;
  if (a.mode === "click") {
    await s.move(x, y); await sleep(30); await s.click(x, y);
  } else if (a.mode === "dbl") {
    await s.move(x, y); await sleep(30);
    await s.click(x, y, "left", 1); await sleep(60); await s.click(x, y, "left", 2);
  } else if (a.mode === "twice") {
    await s.move(x, y); await sleep(30);
    await s.click(x, y, "left", 1); await sleep(40); await s.click(x, y, "left", 1);
  } else if (a.mode === "cancel") {
    // 30px outside the border box, on the side that stays in the viewport.
    let out = p.rect[0] + p.rect[2] + 30;
    if (out > s.args.width - 4) out = Math.max(2, p.rect[0] - 30);
    await s.move(x, y); await sleep(30);
    await s.down(x, y);
    for (let i = 1; i <= 3; i++) { await sleep(30); await s.move(Math.round(x + (out - x) * i / 3), y); }
    await sleep(30); await s.up(out, y);
  } else if (a.mode === "right") {
    await s.move(x, y); await sleep(30); await s.click(x, y, "right", 1);
  }
}

// Runs one action; returns its digest (what compareAction reads).
async function runAction(s, a, ctx) {
  const dg = { id: a.id };
  if (!(await runSetup(s, a.setup))) { dg.missing = true; return dg; }
  if (a.setup?.length) await drain(s);
  const W = s.args.width, H = s.args.height;
  const before = async () => (dg.before = await s.ev("__st.winState()"));
  if (a.op === "tap") {
    if (!a.noPrepare) {
      const p0 = await s.ev(`__st.prepare(${J(a.key)}, "center")`);
      if (!p0.found) { dg.missing = true; return dg; }
      await sleep(120);
    }
    const p = await s.ev(`__st.point(${J(a.key)}, ${J(a.at)})`);
    if (!p.found) { dg.missing = true; return dg; }
    if (a.dx) p.x = Math.min(p.x + a.dx, p.rect[0] + p.rect[2] - 4);
    dg.point = p;
    dg.before = p.win;
    if (!p.inView) { dg.offscreen = true; dg.obs = await observe(s, a); return dg; }
    if (a.dx) { const p2 = await s.ev(`__st.point(${J(a.key)}, "center")`); dg.point.hitNote = "word"; void p2; }
    await doMouse(s, p, a);
    if (a.then?.type) { await sleep(80); await s.type(a.then.type); }
    await sleep(200);
  } else if (a.op === "tapAfterScroll") {
    const p0 = await s.ev(`__st.prepare(${J(a.key)}, "start")`);
    if (!p0.found) { dg.missing = true; return dg; }
    await s.settle(800);
    const p = await s.ev(`__st.point(${J(a.key)}, "center")`);
    if (!p.found) { dg.missing = true; return dg; }
    dg.before = p.win;
    const h = p.rect[3];
    const want = H - 20 - h / 2;
    const dy = Math.round(p.y - want);
    const sy = p.win[1], maxY = p.win[3];
    const ny = Math.max(0, Math.min(maxY, sy + dy));
    const py = Math.round(p.y - (ny - sy));
    dg.point = { ...p, wheelDy: dy, predictedY: py };
    if (py < 0 || py >= H || !p.inView) { dg.offscreen = true; dg.obs = await observe(s, a); return dg; }
    await s.move(p.x, p.y);
    await s.wheel(p.x, p.y, 0, dy);
    // No settle, no evaluate: the click hit-tests whatever the scroll left.
    await s.click(p.x, py);
    dg.point.y = py;
    dg.point.hit = null;
    await sleep(250);
  } else if (a.op === "type") {
    await before();
    await s.type(a.text);
    await sleep(150);
  } else if (a.op === "key") {
    await before();
    await s.key(a.spec, a.n || 1);
    await sleep(a.scrollKey ? 50 : 150);
    if (a.scrollKey) await s.settle(1500);
  } else if (a.op === "focus") {
    await before();
    const ok = await s.ev(`__st.focusKey(${J(a.key)})`);
    if (!ok) { dg.missing = true; return dg; }
    await sleep(100);
  } else if (a.op === "drag") {
    const p0 = await s.ev(`__st.prepare(${J(a.key)}, "center")`);
    if (!p0.found) { dg.missing = true; return dg; }
    await sleep(120);
    const p = await s.ev(`__st.point(${J(a.key)}, "thumb")`);
    dg.point = p; dg.before = p.win;
    if (!p.inView) { dg.offscreen = true; dg.obs = await observe(s, a); return dg; }
    await s.move(p.x, p.y); await sleep(30);
    await s.down(p.x, p.y);
    for (let i = 1; i <= 4; i++) { await sleep(30); await s.move(p.x + Math.round(a.dx * i / 4), p.y); }
    await sleep(30); await s.up(p.x + a.dx, p.y);
    await sleep(150);
  } else if (a.op === "wheel") {
    let x, y;
    if (a.key) {
      const p = await s.ev(`__st.point(${J(a.key)}, "center")`);
      if (!p.found) { dg.missing = true; return dg; }
      dg.point = p;
      dg.before = p.win;
      if (!p.inView) { dg.offscreen = true; dg.obs = await observe(s, a); return dg; }
      ({ x, y } = p);
    } else {
      [x, y] = a.at.map(Math.round);
      await before();
    }
    await s.move(x, y);
    for (let i = 0; i < a.n; i++) await s.wheel(x, y, a.dx || 0, a.dy || 0);
    if (a.reverse) for (let i = 0; i < a.n; i++) await s.wheel(x, y, -(a.dx || 0), -(a.dy || 0));
    await s.settle(2000);
  } else if (a.op === "sbDrag" || a.op === "sbTrack") {
    const w = await s.ev("[__st.winState(), innerHeight, document.documentElement.scrollHeight]");
    dg.before = w[0];
    const vh = w[1], sh = Math.max(w[2], vh);
    const x = W - Math.max(1, Math.round(a.sbw / 2));
    if (a.op === "sbDrag") {
      // Classic scrollbar: arrow buttons of scrollbar width at both ends.
      const track = vh - 2 * a.sbw;
      const thumb = Math.max(20, track * vh / sh);
      const y0 = Math.round(a.sbw + track * w[0][1] / sh + thumb / 2);
      dg.point = { x, y: y0 };
      await s.move(x, y0); await sleep(30);
      await s.down(x, y0);
      for (let i = 1; i <= 5; i++) { await sleep(30); await s.move(x, y0 + Math.round(a.dy * i / 5)); }
      await sleep(30); await s.up(x, y0 + a.dy);
    } else {
      const y = vh - a.sbw - 12;
      dg.point = { x, y };
      await s.move(x, y); await sleep(30); await s.click(x, y);
    }
    await s.settle(1500);
  } else if (a.op === "hoverAfterScroll") {
    const p = await s.ev(`__st.point(${J(a.key)}, "center")`);
    if (!p.found) { dg.missing = true; return dg; }
    dg.before = p.win;
    const dy = Math.round(p.y - H / 2);
    const sy = p.win[1], maxY = p.win[3];
    const ny = Math.max(0, Math.min(maxY, sy + dy));
    const py = Math.round(p.y - (ny - sy));
    dg.point = { ...p, wheelDy: dy, predictedY: py, hit: null };
    if (py < 0 || py >= H || p.x < 0 || p.x >= W) { dg.offscreen = true; dg.obs = await observe(s, a); return dg; }
    await s.move(Math.round(W / 2), Math.round(H / 2));
    await s.wheel(Math.round(W / 2), Math.round(H / 2), 0, dy);
    await s.move(p.x, py);
    dg.point.y = py;
    ctx.hoverPoint = [p.x, py];
    await sleep(200);
  } else if (a.op === "touch") {
    const p0 = await s.ev(`__st.prepare(${J(a.key)}, "center")`);
    if (!p0.found) { dg.missing = true; return dg; }
    await sleep(120);
    const p = await s.ev(`__st.point(${J(a.key)}, "center")`);
    if (!p.found) { dg.missing = true; return dg; }
    dg.point = p; dg.before = p.win;
    if (!p.inView) { dg.offscreen = true; dg.obs = await observe(s, a); return dg; }
    if (a.mode === "tap") await s.tap(p.x, p.y, 50);
    else if (a.mode === "hold") await s.tap(p.x, p.y, 600);
    else if (a.mode === "double") { await s.tap(p.x, p.y, 40); await sleep(100); await s.tap(p.x, p.y, 40); }
    await sleep(350);
  } else if (a.op === "touchDrag") {
    let x, y;
    if (a.key) {
      const p = await s.ev(`__st.point(${J(a.key)}, "center")`);
      if (!p.found) { dg.missing = true; return dg; }
      dg.point = p; dg.before = p.win;
      if (!p.inView) { dg.offscreen = true; dg.obs = await observe(s, a); return dg; }
      ({ x, y } = p);
      y = Math.round(y + Math.min(40, p.rect[3] / 4));
    } else {
      [x, y] = a.at.map(Math.round);
      await before();
    }
    await s.touch("touchStart", [{ x, y }]);
    for (let i = 1; i <= 10; i++) { await sleep(16); await s.touch("touchMove", [{ x, y: y + Math.round(a.dy * i / 10) }]); }
    await sleep(16);
    await s.touch("touchEnd", []);
    await s.settle(2000);
  } else if (a.op === "clickNow") {
    if (!ctx.hoverPoint) { dg.missing = true; return dg; }
    const [x, y] = ctx.hoverPoint;
    dg.point = { x, y };
    await before();
    await s.click(x, y);
    await sleep(200);
  }
  dg.obs = await observe(s, a);
  return dg;
}

// Undo after an action: Escape if the page signature changed, then reload
// if it is still not the baseline.
// The events undo itself causes (Escape, blur) are dropped from the log.
async function undo(s, ctx, resetFocus) {
  const t0 = Date.now();
  const r = await undoSteps(s, ctx, resetFocus);
  await drain(s);
  if (Date.now() - t0 > 5000) process.stderr.write(`(undo ${r} ${Math.round((Date.now() - t0) / 1000)}s)`);
  return r;
}
async function drain(s) {
  try { await s.ev("window.__st ? __st.drain() : null"); } catch (e) { if (e instanceof Hang || e instanceof Crash) throw e; }
}
async function undoSteps(s, ctx, resetFocus) {
  let sig = null;
  // Per-action undo also drops focus, so one action's focus divergence does
  // not cascade into the next action's focus events.
  if (resetFocus) { try { await s.ev("window.__st ? __st.blur() : null"); } catch (e) { if (e instanceof Hang || e instanceof Crash) throw e; } }
  try { sig = await s.ev("window.__st ? __st.sig() : null"); } catch (e) { if (e instanceof Hang || e instanceof Crash) throw e; }
  if (sig !== null && sig === ctx.baseline) return null;
  if (sig !== null) {
    await s.key("Escape");
    await sleep(150);
    try { sig = await s.ev("window.__st ? __st.sig() : null"); } catch (e) { if (e instanceof Hang || e instanceof Crash) throw e; sig = null; }
    if (sig !== null && sig === ctx.baseline) return "escape";
    // Reload only when the page navigated or a dialog/modal stays open (it
    // would block later targets); other leftovers (expanded menus, open
    // details) are accepted as the new baseline, since reloads dominate the
    // run time on toggle-heavy pages.
    const now = String(sig).split("|"), base = String(ctx.baseline).split("|");
    if (sig !== null && now[0] === base[0] && Number(now[1]) <= Number(base[1]) && Number(now[5]) <= Number(base[5])) {
      ctx.baseline = sig;
      return "accepted";
    }
  }
  await s.load();
  ctx.baseline = await s.ev("__st.sig()");
  return "reload";
}

async function checkpoint(s, name, run, noise) {
  try {
    const png = await s.screenshot();
    const f = path.join(s.siteDir, `${name}_${s.label}.png`);
    fs.writeFileSync(f, png);
    run.checkpoints[name] = path.basename(f);
    if (noise) {
      await sleep(300);
      const png2 = await s.screenshot();
      const f2 = path.join(s.siteDir, `${name}_${s.label}_b.png`);
      fs.writeFileSync(f2, png2);
      run.checkpoints[`${name}#b`] = path.basename(f2);
    }
  } catch (e) {
    const c = classify(s.d, e);
    if (c) throw c;
  }
}

// Runs the plan in one browser. `plan` is null for the first Edge run, which
// builds it from its inventory.
async function runBrowser(kind, label, site, plan, siteDir, args) {
  const started = Date.now();
  const run = { label, kind, digests: {}, checkpoints: {}, crashes: [], panics: [], undo: {}, plan: null };
  const s = new Session(kind, label, args, siteDir, site.url);
  const failure = (e, where) => {
    const c = e instanceof Hang || e instanceof Crash ? e : classify(s.d || { crashed: () => false }, e);
    const kindOf = c instanceof Hang ? "hang" : c instanceof Crash ? "crash" : null;
    return { kind: kindOf, message: String(e?.message || e).slice(0, 400), where };
  };
  try {
    try { await s.launch(); } catch (e) { run.launchError = String(e.message || e); return run; }
    try { run.load = await s.load(); } catch (e) {
      const f = failure(e, "load");
      if (f.kind) run.crashes.push({ ...f, family: "load" }); else run.loadError = f.message;
      return run;
    }
    run.href = await s.ev("location.href");
    // Environment, plus a cross-realm probe: the top window's
    // getComputedStyle on a same-origin iframe's element (Chromium allows it).
    run.env = await s.ev(`(function () {
      const r = { scrollbar: innerWidth - document.documentElement.clientWidth, inner: [innerWidth, innerHeight] };
      for (const f of document.querySelectorAll("iframe")) {
        let d = null;
        try { d = f.contentDocument; } catch (_) {}
        if (!d || !d.documentElement) continue;
        try { r.crossRealmComputedStyle = typeof window.getComputedStyle(d.documentElement).display; }
        catch (e) { r.crossRealmComputedStyle = String(e && e.message || e).slice(0, 80); }
        break;
      }
      return r;
    })()`);
    await checkpoint(s, "load", run, kind === "edge" && label === "edge");
    if (!plan) {
      const inv = await s.ev("__st.inventory()", 30000);
      plan = buildPlan(inv, args, site.id);
      run.inventory = { tap: inv.tap.length, input: inv.input.length, scrollers: inv.scrollers.length,
        iframes: inv.iframes.length, below: inv.below.length, scrollbar: inv.scrollbar, scrollHeight: inv.scrollHeight };
    }
    run.plan = plan;
    let fresh = true;
    for (const fam of args.families) {
      const units = plan[fam] || [];
      if (!units.length) continue;
      process.stderr.write(` ${fam}`);
      const ctx = { baseline: null };
      try {
        if (!s.d || s.d.crashed()) await s.relaunch(), fresh = false;
        if (fam === "touch") {
          // Edge exposes touch (maxTouchPoints, ontouchstart, coarse pointer
          // media) only under emulation; Rechrom has no switch and reports
          // its embedding's values. Both environments are recorded and
          // compared as information. Touch runs last, after a reload.
          await s.input(d => d.setTouchEmulation(true), "touch emulation");
          fresh = false;
        }
        if (!fresh) await s.load();
        fresh = false;
        if (fam === "touch") run.touchEnv = await s.ev("__st.env()");
        ctx.baseline = await s.ev("__st.sig()");
        await drain(s);
        let failures = 0;
        for (const u of units) {
         try {
          for (const a of u.actions) {
            let dg;
            const t0 = Date.now();
            try {
              dg = await runAction(s, a, ctx);
              dg.ms = Date.now() - t0;
            } catch (e) {
              if (e instanceof TouchUnsupported) throw e;
              const f = failure(e, a.id);
              if (f.kind) throw Object.assign(e, { actionId: a.id });
              dg = { id: a.id, error: f.message };
            }
            const p = s.collectPanics();
            if (p.length) dg.panics = p;
            run.digests[a.id] = dg;
            process.stderr.write(dg.missing ? "m" : dg.error ? "e" : ".");
            if (dg.ms > 5000) process.stderr.write(`(${a.id} ${Math.round(dg.ms / 1000)}s)`);
            if (dg.missing) break;
            if (a.undo || (u.undoAfter && a === u.actions[u.actions.length - 1])) {
              const r = await undo(s, ctx, true);
              if (r) run.undo[a.id] = r;
            }
          }
          if (u.undoAfter && u.actions.some(a => run.digests[a.id]?.missing)) {
            const r = await undo(s, ctx, true);
            if (r) run.undo[`${u.actions[0].id}:unit`] = r;
          }
         } catch (e) {
          // A crash or hang inside a unit: record it, relaunch, reload and go
          // on with the next unit; after two in one family, give up on it.
          if (e instanceof TouchUnsupported || ++failures >= 2) throw e;
          const f = failure(e, e.actionId || u.label);
          run.crashes.push({ ...f, family: fam, kind: f.kind || "error", diagnostics: s.d?.diagnostics?.() || [] });
          if (e.actionId) run.digests[e.actionId] = { id: e.actionId, [f.kind || "error"]: f.message };
          process.stderr.write(f.kind === "hang" ? "H" : f.kind === "crash" ? "C" : "E");
          await s.relaunch();
          if (fam === "touch") await s.input(d => d.setTouchEmulation(true), "touch emulation");
          await s.load();
          ctx.baseline = await s.ev("__st.sig()");
          await drain(s);
         }
        }
        await checkpoint(s, fam, run, kind === "edge" && label === "edge");
      } catch (e) {
        if (e instanceof TouchUnsupported) {
          // This Rechrom build has no Input.dispatchTouchEvent: skip the family.
          run.touchUnsupported = e.message;
          process.stderr.write("(touch unsupported)");
          continue;
        }
        const f = failure(e, e.actionId || fam);
        run.crashes.push({ ...f, family: fam, kind: f.kind || "error", diagnostics: s.d?.diagnostics?.() || [] });
        if (e.actionId) run.digests[e.actionId] = { id: e.actionId, [f.kind || "error"]: f.message };
        process.stderr.write(f.kind === "hang" ? "H" : f.kind === "crash" ? "C" : "E");
        // Second failure in this family: relaunch and continue with the next family.
        try { await s.relaunch(); fresh = false; } catch (e2) { run.relaunchError = String(e2.message || e2); break; }
      }
    }
  } catch (e) {
    // A failure between load and the families (env probe, checkpoint,
    // inventory) ends this browser's run for the site, not the tool.
    const f = failure(e, "after-load");
    run.crashes.push({ ...f, family: "load", kind: f.kind || "error" });
    if (!f.kind && !run.plan) run.loadError = f.message;
    process.stderr.write(f.kind === "hang" ? "H" : f.kind === "crash" ? "C" : "E");
  } finally {
    try { await s.close(); } catch {}
    run.panics = s.panics;
    run.seconds = Math.round((Date.now() - started) / 100) / 10;
    run.plan = plan;
  }
  return run;
}

// ---------------------------------------------------------------- comparison

const CLASSES = ["crash", "hang", "panic", "event-seq", "target", "focus", "value", "checked", "scroll", "hover", "url", "visual", "error", "missing"];
// Keys with element ids removed: a key that differs only by an id generated
// per load (or per engine) is the same element.
const idFree = k => (k == null ? k : String(k).replace(/#[^>\s|]+/g, "#"));
const keyEq = (a, b) => a === b || (a != null && b != null && idFree(a) === idFree(b));
const COLLAPSE = new Set(["pointermove", "selectionchange"]);
const TARGET_TYPES = new Set(["pointerdown", "mousedown", "mouseup", "click", "dblclick", "auxclick", "contextmenu", "focusin", "input", "change", "keydown"]);

function normEvents(ev) {
  const out = [];
  for (const e of ev || []) {
    const last = out[out.length - 1];
    if (COLLAPSE.has(e.t) && last && last.t === e.t) continue;
    out.push(e);
  }
  return out;
}
const evSig = e => `${e.t}${e.tr === false ? "(untrusted)" : ""}${e.pt ? ` ${e.pt}` : ""}${e.d !== undefined ? ` d${e.d}` : ""}${e.b !== undefined ? ` b${e.b}` : ""}${e.key !== undefined ? ` "${e.key}"` : ""}`;

function seqField(E, R) {
  const count = l => l.reduce((m, e) => m.set(e.t, (m.get(e.t) || 0) + 1), new Map());
  const ce = count(E), cr = count(R);
  const missing = [], extra = [];
  for (const t of new Set([...ce.keys(), ...cr.keys()])) {
    const d = (ce.get(t) || 0) - (cr.get(t) || 0);
    if (d > 0) missing.push(t); else if (d < 0) extra.push(t);
  }
  if (missing.length || extra.length) {
    return [missing.length ? `missing:${missing.sort().slice(0, 3).join(",")}` : "", extra.length ? `extra:${extra.sort().slice(0, 3).join(",")}` : ""]
      .filter(Boolean).join(" ");
  }
  for (let i = 0; i < E.length; i++) {
    if (E[i].t !== R[i].t) return "order";
    if (evSig(E[i]) !== evSig(R[i])) {
      const f = E[i].tr !== R[i].tr ? "isTrusted" : E[i].d !== R[i].d ? "detail" : E[i].b !== R[i].b ? "button" : "key";
      return `${E[i].t}.${f}`;
    }
  }
  return "same";
}

const scrollSame = (eb, ea, rb, ra, i) => {
  if (!eb || !ea || !rb || !ra) return true;
  const de = ea[i] - eb[i], dr = ra[i] - rb[i];
  if (Math.abs(de - dr) <= 2) return true;
  const mi = i + 2;
  if (ea[i] >= ea[mi] - 2 && ra[i] >= ra[mi] - 2) return true;
  if (ea[i] <= 2 && ra[i] <= 2) return true;
  return false;
};

const relHref = (h, base) => (h == null ? h : base && h.replace(/#$/, "") === base.replace(/#$/, "") ? "(loaded url)" : h);

const relTo = self => k => {
  if (!self || typeof k !== "string" || k === "unsupported") return k;
  if (k === self) return "@T";
  for (const sep of [">", " >> ", " |> "]) if (k.startsWith(self + sep)) return "@T" + k.slice(self.length);
  return k;
};
const relObs = (o, rel) => ({ ...o, ev: (o.ev || []).map(e => ({ ...e, k: rel(e.k) })), active: rel(o.active), hover: rel(o.hover) });

// Findings of one action: Rechrom (R) against Edge (E).
function compareAction(a, E, R, ctx) {
  const out = [];
  const add = (cls, field, edge, rechrom, note) => out.push({ class: cls, field, edge, rechrom, ...(note ? { note } : {}) });
  if (!R) return out;
  if (R.crash) { add("crash", "process", null, R.crash); return out; }
  if (R.hang) { add("hang", "evaluate/input", null, R.hang); return out; }
  for (const p of R.panics || []) add("panic", "stderr", null, p.slice(0, 300));
  if (!E || E.missing || E.error || E.crash || E.hang) return out;
  if (R.missing) { add("missing", "element", a.key, null, "plan key not found in Rechrom (live page differs)"); return out; }
  if (R.error) { add("error", String(R.error).replace(/\d+/g, "N").slice(0, 80), null, R.error, "action threw in Rechrom only (page API or transport)"); return out; }
  if (E.offscreen !== R.offscreen) add("target", "inView", !E.offscreen, !R.offscreen);
  if (E.offscreen || R.offscreen) return out;
  if (!E.obs || !R.obs) return out;
  // Observed keys relative to the planned element in each browser (`@T...`):
  // a live page can shift between the two runs, moving the same element to
  // another DOM index path.
  const relE = relTo(E.point?.self || E.obs.self), relR = relTo(R.point?.self || R.obs.self);
  const eo = relObs(E.obs, relE), ro = relObs(R.obs, relR);
  E = { ...E, point: E.point && { ...E.point, hit: relE(E.point.hit) } };
  R = { ...R, point: R.point && { ...R.point, hit: relR(R.point.hit) } };
  // events
  const ev = normEvents(eo.ev), rv = normEvents(ro.ev);
  const f = seqField(ev, rv);
  const evT = e => `${evSig(e)} @${e.k}`;
  if (f !== "same") add("event-seq", f, ev.map(evT).slice(0, 30), rv.map(evT).slice(0, 30));
  else {
    for (let i = 0; i < ev.length; i++) {
      if (TARGET_TYPES.has(ev[i].t) && !keyEq(ev[i].k, rv[i].k)) { add("target", `event:${ev[i].t}`, ev[i].k, rv[i].k); break; }
    }
  }
  if (eo.wheel !== ro.wheel && a.op !== "tap") add("event-seq", "wheel.count", eo.wheel, ro.wheel);
  if (eo.navigated !== ro.navigated) add("url", "navigated", !!eo.navigated, !!ro.navigated);
  // hit test
  const ep = E.point, rp = R.point;
  if (ep && rp && ep.hit !== undefined && ep.hit !== null && rp.hit !== null && rp.hit !== undefined) {
    if (rp.hit === "unsupported") add("target", "elementFromPoint:unsupported", ep.hit, rp.hit);
    else if (!keyEq(ep.hit, rp.hit)) add("target", "elementFromPoint", { hit: ep.hit, rel: ep.rel }, { hit: rp.hit, rel: rp.rel });
  }
  // Rechrom-internal invariant: the mousedown lands where elementFromPoint
  // said just before (only if Edge keeps the same invariant on this action).
  if (rp && rp.hit && rp.hit !== "unsupported" && (a.op === "tap")) {
    const md = l => (l || []).find(e => e.t === "mousedown");
    const em = md(eo.ev), rm = md(ro.ev);
    const edgeHolds = !em || !ep?.hit || keyEq(em.k, ep.hit);
    if (rm && edgeHolds && !keyEq(rm.k, rp.hit)) add("target", "invariant:mousedown!=elementFromPoint", em?.k ?? null, { hit: rp.hit, mousedown: rm.k });
  }
  // focus
  if (!keyEq(eo.active, ro.active)) add("focus", "activeElement", eo.active, ro.active);
  // touched control
  const et = eo.t, rt = ro.t;
  if (et?.found && rt?.found) {
    if (et.v !== rt.v || et.txt !== rt.txt) add("value", "value", et.v ?? et.txt, rt.v ?? rt.txt);
    else if (et.s !== rt.s || et.e !== rt.e) add("value", "selection", [et.s, et.e], [rt.s, rt.e]);
    else if (J(et.sel) !== J(rt.sel) && (et.sel || rt.sel)) add("value", "editable-selection", et.sel ?? null, rt.sel ?? null);
    for (const fld of ["c", "si", "expanded", "pressed", "checked", "selected", "open"]) {
      if (et[fld] !== rt[fld]) add("checked", fld === "c" ? "checked" : fld === "si" ? "selectedIndex" : fld === "open" ? "details.open" : `aria-${fld}`, et[fld] ?? null, rt[fld] ?? null);
    }
  } else if (et?.found !== rt?.found && et) add("missing", "touched-after", et.found, rt?.found ?? null, "control disappeared in one browser after the action");
  // scroll (deltas over the action, clamped edges equal)
  const eb = E.before, rb = R.before;
  if (eb && rb && (!scrollSame(eb, eo.win, rb, ro.win, 1) || !scrollSame(eb, eo.win, rb, ro.win, 0))) {
    // A different scroll range (page height) is a layout difference; such
    // findings group apart from same-range scroll mechanism differences.
    const rangeDiffers = Math.abs(eo.win[3] - ro.win[3]) > 2 || Math.abs(eo.win[2] - ro.win[2]) > 2;
    add("scroll", rangeDiffers ? "window(range differs)" : "window", { before: eb.slice(0, 2), after: eo.win.slice(0, 2), max: eo.win.slice(2) },
      { before: rb.slice(0, 2), after: ro.win.slice(0, 2), max: ro.win.slice(2) });
  }
  if (a.scroller) {
    const es = eo.scr?.[a.key], rs = ro.scr?.[a.key];
    const ebs = ctx.prevScr?.E?.[a.key], rbs = ctx.prevScr?.R?.[a.key];
    if (es && rs) {
      const zero = v => [0, 0, v[2], v[3]];
      const be = ebs || zero(es), br = rbs || zero(rs);
      const same = i => {
        const de = es[i] - be[i], dr = rs[i] - br[i];
        return Math.abs(de - dr) <= 2 || (es[i] >= es[i + 2] - 2 && rs[i] >= rs[i + 2] - 2);
      };
      if (!same(0) || !same(1)) add("scroll", Math.abs(es[3] - rs[3]) > 2 || Math.abs(es[2] - rs[2]) > 2 ? "nested-scroller(range differs)" : "nested-scroller", { offset: es.slice(0, 2), max: es.slice(2) }, { offset: rs.slice(0, 2), max: rs.slice(2) });
    }
  }
  // hover (mouse actions only)
  const mouseAction = ["tap", "tapAfterScroll", "hoverAfterScroll", "clickNow", "drag"].includes(a.op);
  if (mouseAction && eo.hover !== "unsupported" && !keyEq(eo.hover, ro.hover)) add("hover", ":hover", eo.hover, ro.hover);
  // url
  if (relHref(eo.href, ctx.eHref) !== relHref(ro.href, ctx.rHref)) add("url", "location.href", relHref(eo.href, ctx.eHref), relHref(ro.href, ctx.rHref));
  return out;
}

function dilate(mask, w, h, r) {
  const tmp = new Uint8Array(mask.length), out = new Uint8Array(mask.length);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    if (!mask[y * w + x]) continue;
    for (let dx = Math.max(0, x - r); dx <= Math.min(w - 1, x + r); dx++) tmp[y * w + dx] = 1;
  }
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    if (!tmp[y * w + x]) continue;
    for (let dy = Math.max(0, y - r); dy <= Math.min(h - 1, y + r); dy++) out[dy * w + x] = 1;
  }
  return out;
}

// Visual checkpoints: Rechrom vs Edge, with the pixels that change between
// two Edge screenshots (and between the two Edge runs, if any) masked out.
function compareVisual(runs, siteDir, args) {
  const edge = runs.find(r => r.label === "edge"), edge2 = runs.find(r => r.label === "edge2");
  const rech = runs.find(r => r.label === "rechrom");
  const out = {};
  if (!edge || !rech) return out;
  const load = f => { try { return decodePng(fs.readFileSync(path.join(siteDir, f))); } catch { return null; } };
  for (const name of ["load", ...FAMILIES]) {
    const ef = edge.checkpoints[name], rf = rech.checkpoints[name];
    if (!ef || !rf) continue;
    const ei = load(ef), ri = load(rf);
    if (!ei || !ri) continue;
    let mask = null;
    for (const nf of [edge.checkpoints[`${name}#b`], edge2?.checkpoints?.[name]]) {
      const ni = nf && load(nf);
      const m = ni && diffMask(ei, ni);
      if (m) mask = mask ? mask.map((v, i) => v | m[i]) : m;
    }
    const res = pixelDiff(ri, ei, path.join(siteDir, `${name}_diff.png`), mask ? dilate(mask, ei.width, ei.height, 2) : null);
    res.ratio = res.total_pixels ? res.changed_pixels / res.total_pixels : null;
    out[name] = res;
  }
  return out;
}

function compareSite(site, runs, siteDir, args, visual) {
  const edge = runs.find(r => r.label === "edge"), edge2 = runs.find(r => r.label === "edge2");
  const rech = runs.find(r => r.label === "rechrom");
  const res = { id: site.id, url: site.url, category: site.category || "", families: args.families,
    runs: {}, inventory: edge?.inventory || null, counts: {}, findings: [], noiseMasked: 0, actions: 0, compared: 0 };
  for (const r of runs) {
    res.runs[r.label] = { seconds: r.seconds, crashes: r.crashes, launchError: r.launchError, loadError: r.loadError,
      href: r.href, load: r.load, panics: (r.panics || []).slice(0, 5), relaunchError: r.relaunchError, undo: r.undo,
      touchEnv: r.touchEnv, touchUnsupported: r.touchUnsupported };
  }
  const plan = edge?.plan;
  if (!edge || edge.launchError || edge.loadError || !plan) {
    res.verdict = "edge-failed";
    res.note = edge?.launchError || edge?.loadError || (edge?.crashes?.[0]?.message) || "no plan";
    return res;
  }
  if (!rech) { res.verdict = "edge-only"; return res; }
  const ctx = { eHref: edge.href, rHref: rech.href, prevScr: null };
  if (rech.launchError) res.findings.push({ class: "crash", family: "load", kind: "launch", action: null, desc: "launch Rechrom", field: "launch", edge: null, rechrom: rech.launchError, repro: [] });
  if (rech.loadError) res.findings.push({ class: (rech.panics || []).length ? "crash" : "url", family: "load", kind: "load", action: null, desc: `load ${site.url}`, field: "load-error", edge: edge.href, rechrom: rech.loadError, repro: [] });
  for (const c of rech.crashes || []) {
    // Failures outside an action (undo, reload, checkpoint).
    if (c.family !== "load" && !rech.digests[c.where]) res.findings.push({ class: c.kind === "hang" ? "hang" : "crash", family: c.family, kind: "between-actions",
      action: c.where, desc: `undo/reload/checkpoint after ${c.where}`, field: c.kind, edge: null, rechrom: c.message, repro: [], diagnostics: c.diagnostics });
    if (c.family === "load") res.findings.push({ class: c.kind === "hang" ? "hang" : "crash", family: "load", kind: "load", action: null, desc: `load ${site.url}`, field: c.kind, edge: null, rechrom: c.message, repro: [], diagnostics: c.diagnostics });
  }
  if (rech.env && edge.env && rech.env.scrollbar !== edge.env.scrollbar) {
    res.findings.push({ class: "scroll", family: "load", kind: "load", action: null, desc: `load ${site.url}`, field: "classic-scrollbar-width",
      edge: edge.env.scrollbar, rechrom: rech.env.scrollbar, repro: [] });
  }
  if (rech.env?.crossRealmComputedStyle && edge.env?.crossRealmComputedStyle && rech.env.crossRealmComputedStyle !== edge.env.crossRealmComputedStyle) {
    res.findings.push({ class: "error", family: "load", kind: "load", action: null, desc: "top window getComputedStyle(iframe element)",
      field: "cross-realm getComputedStyle", edge: edge.env.crossRealmComputedStyle, rechrom: rech.env.crossRealmComputedStyle, repro: [] });
  }
  if (rech.href && edge.href && rech.href !== edge.href) res.findings.push({ class: "url", family: "load", kind: "load", action: null, desc: `load ${site.url}`, field: "url-after-load", edge: edge.href, rechrom: rech.href, repro: [] });
  for (const fam of args.families) {
    ctx.prevScr = { E: {}, R: {} };
    for (const u of plan[fam] || []) {
      // A value/checked divergence persists through the rest of its unit;
      // repeats are kept but marked `cascade` and left out of the counts.
      const diverged = new Set();
      for (const a of u.actions) {
        const E = edge.digests[a.id], R = rech.digests[a.id];
        if (!E && !R) continue;
        res.actions++;
        if (E && R && !E.missing && !R.missing) res.compared++;
        let fs_ = compareAction(a, E, R, ctx);
        if (edge2 && fs_.length) {
          const noise = new Set(compareAction(a, E, edge2.digests[a.id], { ...ctx, rHref: edge2.href }).map(f => `${f.class}|${f.field}`));
          const before = fs_.length;
          fs_ = fs_.filter(f => ["crash", "hang", "panic"].includes(f.class) || !noise.has(`${f.class}|${f.field}`));
          res.noiseMasked += before - fs_.length;
        }
        // Edge racing itself: a non-cancelled click whose pointerdown and
        // pointerup hit different elements (it hit-tested the mousedown
        // before applying the preceding wheel scroll). Rechrom is not judged
        // against such an action.
        // For wheel-then-act actions Edge is judged against the geometric
        // expectation (the planned element): an Edge that missed it hit-tested
        // before applying the wheel scroll.
        // Race checks compare one browser's own keys, so ids must match
        // exactly (keyEq's id-free form would equate any two id'd elements).
        let race = false;
        if (E?.obs) {
          const first = t => (E.obs.ev || []).find(e => e.t === t);
          const pd = first("pointerdown"), pu = first("pointerup");
          if (a.mode !== "cancel" && pd && pu && pd.k !== pu.k) race = true;
          const self = E.point?.self;
          const within = k => !!k && !!self && (k === self || k.startsWith(self + ">") || k.startsWith(self + " >> ") || k.startsWith(self + " |> "));
          if (a.op === "tapAfterScroll" && pd && !within(pd.k)) race = true;
          if (a.op === "hoverAfterScroll" && !within(E.obs.hover)) race = true;
          if (a.op === "clickNow" && ctx.prevRace) race = true;
        }
        // Rechrom racing the same way: for a wheel-then-click, a pointerdown
        // that hit pre-scroll content and a pointerup on the planned element
        // means its wheel scroll reached the main thread between the two
        // (both browsers do this run to run). A Rechrom whose pointerup also
        // misses the planned element (the scroll never landed) stays a
        // finding.
        if (!race && a.op === "tapAfterScroll" && R?.obs) {
          const first = t => (R.obs.ev || []).find(e => e.t === t);
          const pd = first("pointerdown"), pu = first("pointerup");
          const self = R.point?.self;
          const within = k => !!k && !!self && (k === self || k.startsWith(self + ">") || k.startsWith(self + " >> ") || k.startsWith(self + " |> "));
          if (pd && pu && pd.k !== pu.k && within(pu.k) && !within(pd.k)) race = true;
        }
        ctx.prevRace = race;
        if (race) for (const f of fs_) if (!["crash", "hang", "panic"].includes(f.class)) f.edgeRace = true;
        const now = new Set(fs_.filter(f => f.class === "value" || f.class === "checked").map(f => f.class));
        for (const f of fs_) if (now.has(f.class) && diverged.has(f.class)) f.cascade = true;
        for (const c of ["value", "checked"]) { if (now.has(c)) diverged.add(c); else diverged.delete(c); }
        for (const f of fs_) {
          res.findings.push({ ...f, family: fam, kind: a.kind, action: a.id, desc: a.desc, repro: a.repro,
            point: R?.point ? { edge: E?.point ? [E.point.x, E.point.y] : null, rechrom: [R.point.x, R.point.y] } : undefined,
            events: f.class === "event-seq" ? undefined : (E?.obs && R?.obs ? { edge: normEvents(E.obs.ev).map(e => `${evSig(e)} @${e.k}`).slice(0, 12), rechrom: normEvents(R.obs.ev).map(e => `${evSig(e)} @${e.k}`).slice(0, 12) } : undefined) });
        }
        if (E?.obs?.scr) Object.assign(ctx.prevScr.E, E.obs.scr);
        if (R?.obs?.scr) Object.assign(ctx.prevScr.R, R.obs.scr);
      }
    }
  }
  for (const [name, v] of Object.entries(visual || {})) {
    if (name === "load" || v.error) continue;
    const base = visual.load?.ratio ?? 0;
    if (v.ratio > args.pixelThreshold && v.ratio > base + args.pixelThreshold) {
      res.findings.push({ class: "visual", family: name, kind: "checkpoint", action: `${name}.end`, desc: `screenshot at the end of the ${name} family`,
        field: "pixels", edge: `load diff ${(base * 100).toFixed(2)}%`, rechrom: `${(v.ratio * 100).toFixed(2)}% changed (${v.changed_pixels} px, noise ${v.noise_pixels ?? 0})`,
        repro: [], images: [`${name}_edge.png`, `${name}_rechrom.png`, `${name}_diff.png`] });
    }
  }
  res.visual = visual;
  for (const f of res.findings) if (!f.cascade && !f.edgeRace) res.counts[f.class] = (res.counts[f.class] || 0) + 1;
  res.cascades = res.findings.filter(f => f.cascade).length;
  res.edgeRaces = res.findings.filter(f => f.edgeRace).length;
  const bugs = res.findings.filter(f => f.class !== "missing" && !f.cascade && !f.edgeRace).length;
  res.verdict = res.findings.some(f => f.class === "crash" || f.class === "hang") ? "crash" : bugs ? "diverged" : "pass";
  return res;
}

// ---------------------------------------------------------------- report

const esc = s => String(s ?? "").replace(/[&<>"]/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
const short = (v, n = 140) => { const s = typeof v === "string" ? v : JSON.stringify(v ?? null); return s.length > n ? s.slice(0, n - 3) + "..." : s; };

// Mechanism groups: identical (class, family.kind, field) across sites,
// sorted by the number of sites affected.
function groupFindings(results) {
  const groups = new Map();
  for (const r of results) {
    for (const f of r.findings || []) {
      if (f.cascade || f.edgeRace) continue;
      const field = f.class === "crash" || f.class === "hang" || f.class === "panic" ? String(f.field || "").replace(/\d+/g, "N").slice(0, 60) : f.field;
      const k = `${f.class} | ${f.family}.${f.kind} | ${field}`;
      if (!groups.has(k)) groups.set(k, { key: k, class: f.class, family: f.family, kind: f.kind, field, sites: new Map(), total: 0 });
      const g = groups.get(k);
      g.total++;
      if (!g.sites.has(r.id)) g.sites.set(r.id, { site: r.id, url: r.url, action: f.action, desc: f.desc, edge: f.edge, rechrom: f.rechrom, repro: f.repro, events: f.events, point: f.point });
    }
  }
  return [...groups.values()].map(g => ({ ...g, siteCount: g.sites.size, sites: [...g.sites.keys()], examples: [...g.sites.values()].slice(0, 6) }))
    .sort((a, b) => (a.class === "missing") - (b.class === "missing") || b.siteCount - a.siteCount || b.total - a.total);
}

function writeReport(outDir, args) {
  const results = [];
  for (const d of fs.readdirSync(outDir, { withFileTypes: true })) {
    const f = path.join(outDir, d.name, "stress.json");
    if (d.isDirectory() && fs.existsSync(f)) results.push(JSON.parse(fs.readFileSync(f, "utf8")));
  }
  results.sort((a, b) => (a.category === "fixture") - (b.category === "fixture") || a.id.localeCompare(b.id));
  const groups = groupFindings(results);
  const summary = { generated: new Date().toISOString(), viewport: [args.width, args.height], classes: CLASSES,
    totals: {}, sites: results.map(r => ({ id: r.id, url: r.url, verdict: r.verdict, counts: r.counts, actions: r.actions,
      compared: r.compared, seconds: { edge: r.runs?.edge?.seconds, rechrom: r.runs?.rechrom?.seconds }, note: r.note })),
    groups: groups.map(g => ({ key: g.key, class: g.class, family: g.family, kind: g.kind, field: g.field, sites: g.siteCount,
      findings: g.total, siteIds: g.sites, examples: g.examples.slice(0, 3) })) };
  for (const r of results) for (const [c, n] of Object.entries(r.counts || {})) summary.totals[c] = (summary.totals[c] || 0) + n;
  fs.writeFileSync(path.join(outDir, "summary.json"), JSON.stringify(summary, null, 1));
  const color = { pass: "#cfc", diverged: "#fdb", crash: "#f88", "edge-failed": "#ddd", "edge-only": "#ddd" };
  let html = `<!DOCTYPE html><html><head><meta charset="utf-8"><title>Rechrom interaction stress</title><style>
body{font:13px system-ui,sans-serif;margin:16px}table{border-collapse:collapse;margin-bottom:16px}td,th{border:1px solid #bbb;padding:3px 6px;vertical-align:top}
th{background:#eee}code{font-size:11px}.small{font-size:11px;color:#333}details{margin:4px 0}summary{cursor:pointer}td.z{color:#bbb}
</style></head><body><h1>Rechrom vs Edge interaction stress</h1>
<p>${esc(summary.generated)}, viewport ${args.width}x${args.height}, DPR 1, ${results.length} sites. Totals: ${Object.entries(summary.totals).map(([k, v]) => `${esc(k)} ${v}`).join(", ")}.
"missing" means a plan element from Edge was not found in Rechrom (live page differs); it is not a bug class.</p>
<h2>Mechanisms (grouped across sites)</h2><table><tr><th>class</th><th>family.action</th><th>field</th><th>sites</th><th>findings</th><th>examples (Edge vs Rechrom)</th></tr>`;
  for (const g of groups) {
    html += `<tr><td>${esc(g.class)}</td><td>${esc(g.family)}.${esc(g.kind)}</td><td><code>${esc(g.field)}</code></td><td>${g.siteCount}<div class=small>${g.sites.slice(0, 12).map(s => `<a href="#${esc(s)}">${esc(s)}</a>`).join(", ")}</div></td><td>${g.total}</td>
<td class=small><details><summary>${esc(g.examples[0].site)}: ${esc(short(g.examples[0].desc, 90))}</summary>${g.examples.map(e => `<p><b>${esc(e.site)}</b> ${esc(e.action)} ${esc(e.desc)}<br>edge: <code>${esc(short(e.edge, 300))}</code><br>rechrom: <code>${esc(short(e.rechrom, 300))}</code>${e.events ? `<br>events edge: <code>${esc(short(e.events.edge, 300))}</code><br>events rechrom: <code>${esc(short(e.events.rechrom, 300))}</code>` : ""}<br>repro: ${esc((e.repro || []).join(" → "))} → <b>${esc(e.desc)}</b></p>`).join("")}</details></td></tr>`;
  }
  html += `</table><h2>Sites</h2><table><tr><th>site</th><th>verdict</th><th>actions (compared)</th>${CLASSES.map(c => `<th>${esc(c)}</th>`).join("")}<th>s E/R</th></tr>`;
  for (const r of results) {
    html += `<tr><td><a href="#${esc(r.id)}">${esc(r.id)}</a></td><td style="background:${color[r.verdict] || "#fff"}">${esc(r.verdict)}${r.note ? `<div class=small>${esc(short(r.note, 80))}</div>` : ""}</td><td>${r.actions ?? "-"} (${r.compared ?? "-"})</td>${CLASSES.map(c => `<td class="${r.counts?.[c] ? "" : "z"}">${r.counts?.[c] || 0}</td>`).join("")}<td>${esc(r.runs?.edge?.seconds ?? "-")}/${esc(r.runs?.rechrom?.seconds ?? "-")}</td></tr>`;
  }
  html += "</table>";
  for (const r of results) {
    html += `<h2 id="${esc(r.id)}">${esc(r.id)} <span style="background:${color[r.verdict] || "#fff"}">${esc(r.verdict)}</span></h2><p class=small><a href="${esc(r.url)}">${esc(r.url)}</a>; inventory ${esc(J(r.inventory))}; noise-masked ${r.noiseMasked || 0}</p>`;
    const imgs = (r.findings || []).filter(f => f.images);
    for (const f of imgs) html += `<p class=small>${esc(f.desc)}: ${esc(f.rechrom)} ${f.images.map(i => `<a href="${esc(r.id)}/${esc(i)}"><img loading=lazy src="${esc(r.id)}/${esc(i)}" width=240></a>`).join(" ")}</p>`;
    const fs_ = (r.findings || []).filter(f => !f.images);
    if (!fs_.length) continue;
    html += `<details><summary>${fs_.length} findings</summary><table class=small><tr><th>action</th><th>class / field</th><th>edge</th><th>rechrom</th></tr>`;
    for (const f of fs_.slice(0, 400)) {
      html += `<tr${f.cascade || f.edgeRace ? ' style="color:#999"' : ""}><td>${esc(f.action)} ${esc(f.desc)}</td><td>${esc(f.class)}${f.cascade ? " (cascade)" : f.edgeRace ? " (edge race)" : ""}<br><code>${esc(f.field)}</code></td><td><code>${esc(short(f.edge, 200))}</code></td><td><code>${esc(short(f.rechrom, 200))}</code></td></tr>`;
    }
    html += "</table></details>";
  }
  html += "</body></html>";
  fs.writeFileSync(path.join(outDir, "report.html"), html);
  return summary;
}

// ---------------------------------------------------------------- main

function finishSite(site, runs, siteDir, args, visual) {
  const res = compareSite(site, runs, siteDir, args, visual);
  fs.writeFileSync(path.join(siteDir, "stress.json"), JSON.stringify(res, null, 1));
  // Keep checkpoint screenshots only for families with a visual finding.
  const keep = new Set(res.findings.filter(f => f.images).flatMap(f => f.images));
  for (const f of fs.readdirSync(siteDir)) if (f.endsWith(".png") && !keep.has(f)) fs.rmSync(path.join(siteDir, f), { force: true });
  const c = Object.entries(res.counts).map(([k, v]) => `${k}:${v}`).join(" ");
  console.log(`${site.id.padEnd(24)} ${String(res.verdict).padEnd(11)} ${res.actions} actions ${c}`);
  return res;
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  if (args.list) {
    for (const s of selectSites(args)) console.log(`${s.id.padEnd(26)} ${s.url}`);
    return;
  }
  const outDir = path.resolve(args.out);
  fs.mkdirSync(outDir, { recursive: true });
  if (!args.reportOnly) {
    const sites = selectSites(args);
    for (const site of sites) {
      const siteDir = path.join(outDir, site.id);
      if (args.recompare) {
        const raw = path.join(siteDir, "runs.json.gz");
        if (!fs.existsSync(raw)) continue;
        const saved = JSON.parse(zlib.gunzipSync(fs.readFileSync(raw)).toString("utf8"));
        finishSite(site, saved.runs, siteDir, { ...args, families: saved.families || args.families }, saved.visual);
        continue;
      }
      fs.rmSync(siteDir, { recursive: true, force: true });
      fs.mkdirSync(siteDir, { recursive: true });
      process.stderr.write(`${site.id} ${site.url}\n`);
      const runs = [];
      const t0 = Date.now();
      process.stderr.write(" edge:");
      const first = await runBrowser("edge", "edge", site, null, siteDir, args);
      process.stderr.write(` [${first.seconds}s]\n`);
      runs.push(first);
      if (first.plan && !first.loadError && !first.launchError) {
        if (args.edgeRuns > 1) {
          process.stderr.write(" edge2:");
          const second = await runBrowser("edge", "edge2", site, first.plan, siteDir, args);
          process.stderr.write(` [${second.seconds}s]\n`);
          runs.push(second);
        }
        process.stderr.write(" rechrom:");
        const r = await runBrowser("rechrom", "rechrom", site, first.plan, siteDir, args);
        process.stderr.write(` [${r.seconds}s]\n`);
        runs.push(r);
      }
      const visual = compareVisual(runs, siteDir, args);
      fs.writeFileSync(path.join(siteDir, "runs.json.gz"), zlib.gzipSync(JSON.stringify({ families: args.families, runs, visual })));
      try { fs.rmSync(path.join(siteDir, "_tmp"), { recursive: true, force: true }); } catch {}
      for (const f of fs.readdirSync(siteDir)) if (f.startsWith("_profile")) { try { fs.rmSync(path.join(siteDir, f), { recursive: true, force: true }); } catch {} }
      finishSite(site, runs, siteDir, args, visual);
      process.stderr.write(` site total ${Math.round((Date.now() - t0) / 1000)}s\n`);
    }
  }
  const summary = writeReport(outDir, args);
  console.log(`report: ${path.join(outDir, "report.html")} (${summary.sites.length} sites; totals ${J(summary.totals)})`);
}

main().catch(error => {
  console.error(error?.stack || String(error));
  process.exit(1);
});
