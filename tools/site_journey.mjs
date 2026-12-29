#!/usr/bin/env node
// Real-site correctness journey: one generic user journey, identical in
// headless Rechrom and headless Microsoft Edge, judged against Edge.
//
//   load -> wheel to the bottom in viewport-height steps -> wheel back to the
//   top -> click up to N non-navigating clickables (each undone) -> click
//   the first text input and type -> Tab x10 -> hover the first link
//
// After every step a CHECK captures, in each browser: a screenshot, the
// page state (location, scroll, scrollHeight, focused element, aria-expanded
// values, open details/dialogs/popovers, :hover chain, visible element count),
// the boxes of every element intersecting the viewport (keyed by DOM path),
// page errors since the previous check and crash/hang status.
//
// Edge runs first (it chooses the plan: scroll step count, which clickables,
// input and link, by stable keys), then Edge again in a fresh process (the
// "noise" run: whatever differs between two Edge runs is masked out of the
// Rechrom comparison), then Rechrom, which resolves the same keys against its
// own geometry. One browser process at a time.
//
// Zero dependencies: Node >= 22.
//
//   node tools/site_journey.mjs --rechrom <rechrom.exe> --sites tools/site_journey_sites.json \
//     --out <dir> [--only id[,id]] [--max-clicks 10] [--runs 2] [--edge <msedge.exe>] \
//     [--edge-only] [--report-only] [--recompare] [--pixel-threshold 0.002]
//
// --recompare rebuilds each site's result.json from its saved runs.json.gz and
// screenshots without launching a browser; --report-only rewrites only the
// aggregated report.
//
// Output: <out>/<site>/<step>_{rechrom,edge,edge2,diff}.png, <out>/<site>/result.json,
// <out>/report.json and <out>/report.html (aggregated over every site of the
// sites file that has a result.json, so chunked runs share one report).

import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import {
  sleep, pressKey, evaluateRetry, RechromDriver, EdgeDriver, decodePng, diffMask, pixelDiff, DEFAULT_EDGE,
} from "./browser_drivers.mjs";

// ---------------------------------------------------------------- CLI

function parseArgs(argv) {
  const args = { width: 1280, height: 720, only: null, maxClicks: 10, runs: 2, edge: DEFAULT_EDGE,
    edgeOnly: false, reportOnly: false, recompare: false, pixelThreshold: 0.002, boxCap: 3000 };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const next = () => argv[++i];
    if (a === "--rechrom") args.rechrom = next();
    else if (a === "--edge") args.edge = next();
    else if (a === "--sites") args.sites = next();
    else if (a === "--out") args.out = next();
    else if (a === "--only") args.only = next().split(",");
    else if (a === "--max-clicks") args.maxClicks = Number(next());
    else if (a === "--runs") args.runs = Math.max(1, Number(next()));
    else if (a === "--width") args.width = Number(next());
    else if (a === "--height") args.height = Number(next());
    else if (a === "--pixel-threshold") args.pixelThreshold = Number(next());
    else if (a === "--edge-only") args.edgeOnly = true;
    else if (a === "--report-only") args.reportOnly = true;
    else if (a === "--recompare") args.recompare = true;
    else throw new Error(`unknown argument ${a}`);
  }
  if (!args.sites || !args.out) {
    throw new Error("usage: site_journey.mjs --rechrom EXE --sites FILE --out DIR [--only id] [--max-clicks 10] [--runs 2]");
  }
  if (!args.rechrom && !args.edgeOnly && !args.reportOnly && !args.recompare) throw new Error("--rechrom is required");
  return args;
}

// ---------------------------------------------------------------- page-side JS

// Installed after each load (window.__sj). Element keys:
//  - box key: DOM path from <html>, one `tag[#id]:nth-child(n)` segment per
//    level (classes are left out: feature-detection classes such as
//    html.js / html.no-webp legitimately differ between engines and would
//    re-key every element); ids that look generated are left out too.
//  - control key: `#id`, else `tag|role|text#n` (text = aria-label or
//    textContent, 40 chars; n = index among same tag+role+text).
const PAGE_LIB = String.raw`
(function () {
  if (window.__sj) return;
  const VW = innerWidth, VH = innerHeight;
  const errors = [];
  window.addEventListener("error", e => { errors.push(String(e.message || (e.error && e.error.message) || "error").slice(0, 300)); }, true);
  window.addEventListener("unhandledrejection", e => {
    const r = e.reason;
    errors.push(("unhandledrejection: " + String(r && r.message || r)).slice(0, 300));
  });
  function goodId(e) {
    const id = e.id;
    // A hex hash segment (search-main-b9ea5dff) is generated per response,
    // like a long digit run: the two browsers may get different ones.
    return !!id && !/[:\s>]|\d{3,}|(^|[-_])(?=[0-9a-f]*\d)(?=[0-9a-f]*[a-f])[0-9a-f]{6,}($|[-_])/i.test(id) &&
      id.length < 40 && document.getElementById(id) === e;
  }
  let cache = new Map();
  function boxPath(e) {
    if (!e || e.nodeType !== 1) return null;
    let p = cache.get(e);
    if (p !== undefined) return p;
    let seg = e.localName;
    if (goodId(e)) seg += "#" + e.id;
    const parent = e.parentElement;
    if (parent) {
      let n = 1;
      for (let s = e.previousElementSibling; s; s = s.previousElementSibling) n++;
      seg += ":nth-child(" + n + ")";
      p = boxPath(parent) + ">" + seg;
    } else p = seg;
    cache.set(e, p);
    return p;
  }
  function norm(s) { return String(s == null ? "" : s).replace(/\s+/g, " ").trim().slice(0, 40); }
  function textOf(e) {
    return norm(e.getAttribute("aria-label") || e.textContent || e.getAttribute("title") ||
      e.getAttribute("placeholder") || e.getAttribute("name") || "");
  }
  function key(e) {
    if (!e || e.nodeType !== 1) return null;
    if (goodId(e)) return "#" + e.id;
    const tag = e.localName, role = e.getAttribute("role") || "", text = textOf(e);
    let n = 0;
    for (const o of document.getElementsByTagName(tag)) {
      if (o === e) break;
      if ((o.getAttribute("role") || "") === role && textOf(o) === text) n++;
    }
    return tag + "|" + role + "|" + text + "#" + n;
  }
  function find(k) {
    if (k[0] === "#") return document.getElementById(k.slice(1));
    const m = /^([^|]*)\|([^|]*)\|(.*)#(\d+)$/.exec(k);
    if (!m) return null;
    let n = Number(m[4]);
    for (const o of document.getElementsByTagName(m[1])) {
      if ((o.getAttribute("role") || "") === m[2] && textOf(o) === m[3]) { if (n === 0) return o; n--; }
    }
    return null;
  }
  function visible(e) {
    const r = e.getBoundingClientRect();
    if (r.width < 8 || r.height < 8) return false;
    if (r.right <= 0 || r.left >= VW) return false;
    if (typeof e.checkVisibility === "function") {
      try { return e.checkVisibility({ visibilityProperty: true, opacityProperty: true }); } catch (_) {}
    }
    const cs = getComputedStyle(e);
    return cs.display !== "none" && cs.visibility !== "hidden" && cs.opacity !== "0";
  }
  function offPage(a) {
    const h = a.getAttribute("href");
    if (h == null) return false;
    if (h === "" || h[0] === "#" || /^javascript:/i.test(h)) return false;
    try {
      const u = new URL(a.href, location.href);
      return !(u.origin === location.origin && u.pathname === location.pathname && u.search === location.search);
    } catch (_) { return true; }
  }
  function clickables(max) {
    const sel = "button,[role=button],[role=tab],summary,[aria-expanded],[aria-controls]";
    const out = [], seen = new Set();
    for (const e of document.querySelectorAll(sel)) {
      if (out.length >= max) break;
      if (e.disabled || e.closest("[aria-hidden=true],[inert]")) continue;
      const a = e.closest("a[href]");
      if (a && offPage(a)) continue;
      const submit = (e.localName === "button" && e.type === "submit") ||
        (e.localName === "input" && (e.type === "submit" || e.type === "image"));
      if (submit && e.form) continue;
      if (!visible(e)) continue;
      const k = key(e);
      if (!k || seen.has(k)) continue;
      seen.add(k);
      out.push({ key: k, tag: e.localName, label: textOf(e) });
    }
    return out;
  }
  function firstInput() {
    const sel = "input:not([type]),input[type=text],input[type=search],input[type=email],input[type=url]," +
      "input[type=tel],input[type=number],textarea,[contenteditable]:not([contenteditable=false])";
    for (const e of document.querySelectorAll(sel)) {
      if (e.disabled || e.readOnly) continue;
      if (visible(e)) return { key: key(e), tag: e.localName, label: textOf(e) };
    }
    return null;
  }
  function firstLink() {
    for (const e of document.querySelectorAll("a[href]")) {
      if (visible(e) && norm(e.textContent)) return { key: key(e), tag: "a", label: textOf(e) };
    }
    return null;
  }
  function prepare(k) {
    const e = find(k);
    if (!e) return { found: false };
    if (typeof e.scrollIntoView === "function") {
      e.scrollIntoView({ block: "center", inline: "center" });
      return { found: true, scroll: "scrollIntoView" };
    }
    // Engine without Element.scrollIntoView: centre it with a window scroll
    // (nested scrollers are not scrolled).
    const r = e.getBoundingClientRect();
    window.scrollTo(Math.max(0, scrollX + r.left + r.width / 2 - VW / 2), Math.max(0, scrollY + r.top + r.height / 2 - VH / 2));
    return { found: true, scroll: "unsupported:scrollIntoView" };
  }
  function target(k) {
    const e = find(k);
    if (!e) return { found: false };
    const r = e.getBoundingClientRect();
    const x = Math.round(r.left + r.width / 2), y = Math.round(r.top + r.height / 2);
    const inViewport = x >= 0 && y >= 0 && x < VW && y < VH && r.width > 0 && r.height > 0;
    let hit = null, hitOk = false;
    if (inViewport && typeof document.elementFromPoint !== "function") hitOk = "unsupported";
    else if (inViewport) {
      hit = document.elementFromPoint(x, y);
      hitOk = !!hit && (e === hit || e.contains(hit) || hit.contains(e));
    }
    cache = new Map();
    return { found: true, x, y, inViewport, hitOk, hit: hit ? boxPath(hit) : null,
      rect: [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)] };
  }
  function qAll(sel) { try { return Array.from(document.querySelectorAll(sel)); } catch (_) { return null; } }
  function sig() {
    const s = state(true);
    return JSON.stringify([s.href, s.aria, s.openDetails, s.openDialogs, s.popovers]);
  }
  function state(light) {
    cache = new Map();
    const st = {};
    st.href = location.href;
    st.scrollX = Math.round(scrollX); st.scrollY = Math.round(scrollY);
    const de = document.documentElement, b = document.body;
    st.scrollHeight = Math.max(de ? de.scrollHeight : 0, b ? b.scrollHeight : 0);
    const a = document.activeElement;
    st.active = a && a !== b && a !== de ? key(a) : null;
    st.aria = {};
    let n = 0;
    for (const e of document.querySelectorAll("[aria-expanded]")) {
      if (n++ >= 300) break;
      st.aria[boxPath(e)] = e.getAttribute("aria-expanded");
    }
    st.openDetails = (qAll("details[open]") || []).map(boxPath);
    st.openDialogs = (qAll("dialog[open]") || []).map(boxPath);
    const pop = qAll(":popover-open");
    st.popovers = pop === null ? "unsupported" : pop.map(boxPath);
    if (light) return st;
    const hov = qAll(":hover");
    st.hover = hov === null ? "unsupported" : hov.map(boxPath).slice(-8);
    if (a && (a.localName === "textarea" || (a.localName === "input" && /^(text|search|email|url|tel|number|password)$/.test(a.type)))) st.activeValue = String(a.value).slice(0, 60);
    else if (a && a.isContentEditable) st.activeValue = norm(a.textContent);
    return st;
  }
  function boxes(cap) {
    cache = new Map();
    const out = {};
    let count = 0, kept = 0;
    const all = document.getElementsByTagName("*");
    for (let i = 0; i < all.length; i++) {
      const e = all[i];
      const t = e.localName;
      if (t === "head" || t === "script" || t === "style" || t === "meta" || t === "link" || t === "title") continue;
      const r = e.getBoundingClientRect();
      if (!(r.width > 0 && r.height > 0)) continue;
      if (r.bottom <= 0 || r.top >= VH || r.right <= 0 || r.left >= VW) continue;
      count++;
      if (kept >= cap) continue;
      kept++;
      const cls = typeof e.className === "string" ? e.className.trim().split(/\s+/).slice(0, 2).join(".").slice(0, 40) : "";
      out[boxPath(e)] = [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height), cls];
    }
    return { count, boxes: out };
  }
  function check(cap) {
    const s = state(false);
    const b = boxes(cap);
    s.visibleCount = b.count;
    return { state: s, boxes: b.boxes, errors: errors.splice(0, errors.length) };
  }
  window.__sj = { key, find, clickables, firstInput, firstLink, prepare, target, sig, state, check };
})()`;

// ---------------------------------------------------------------- browser steps

async function ensureLib(d) {
  let ok = false;
  try { ok = await d.evaluate("!!window.__sj"); } catch {}
  if (!ok) await d.run(PAGE_LIB);
}

async function settle(d, maxMs = 3000) {
  try {
    await d.run("window.__sjRaf=0;window.requestAnimationFrame(function(){window.requestAnimationFrame(function(){window.__sjRaf=1;});})");
    const deadline = Date.now() + 1000;
    while (Date.now() < deadline) {
      if (await d.evaluate("window.__sjRaf===1")) break;
      await sleep(30);
    }
  } catch {}
  await sleep(100);
  let previous = null;
  const deadline = Date.now() + maxMs;
  while (Date.now() < deadline) {
    let sig = null;
    try { sig = await d.evaluate("[scrollX,scrollY,document.documentElement.scrollHeight].join()"); } catch {}
    if (sig !== null && sig === previous) break;
    previous = sig;
    await sleep(150);
  }
}

// Load, network quiet (resource timing entries stable 500 ms, cap 5 s),
// fonts (cap 1 s), two animation frames, then install the page library.
async function load(d, url) {
  const info = {};
  try { await d.run("window.__sjNav=1"); } catch {}
  try { await d.mouse("mouseMoved", 0, 0); } catch {}
  await d.navigate(url);
  const start = Date.now();
  let loaded = false, committed = false;
  while (Date.now() - start < 30000) {
    if (d.crashed()) throw new Error("browser process exited during load");
    try {
      const s = await d.evaluate("[window.__sjNav===undefined, document.readyState, location.href]");
      if (s[0] && s[2] !== "about:blank") committed = true;
      if (committed && s[1] === "complete") { loaded = true; break; }
    } catch (e) { if (/timeout/i.test(e.message) && d.kind === "rechrom") throw e; }
    await sleep(150);
  }
  info.loadMs = Date.now() - start;
  if (!committed) throw new Error("navigation did not commit within 30 s");
  if (!loaded) info.loadTimeout = true;
  let prev = -1, stableSince = Date.now();
  const quietDeadline = Date.now() + 5000;
  while (Date.now() < quietDeadline) {
    let n = -2;
    try { n = await d.evaluate("performance.getEntriesByType ? performance.getEntriesByType('resource').length : 0"); } catch {}
    if (n !== prev) { prev = n; stableSince = Date.now(); }
    else if (Date.now() - stableSince >= 500) break;
    await sleep(100);
  }
  const fontDeadline = Date.now() + 1000;
  while (Date.now() < fontDeadline) {
    let s = "n/a";
    try { s = await d.evaluate("document.fonts ? document.fonts.status : 'n/a'"); } catch {}
    if (s !== "loading") break;
    await sleep(100);
  }
  await settle(d);
  await ensureLib(d);
  info.href = await evaluateRetry(d, "location.href");
  return info;
}

class Crash extends Error {}

function classifyFailure(d, e) {
  if (d.crashed()) return new Crash(`process exited ${JSON.stringify(d.exitInfo())}`);
  // Rechrom terminates a Page whose document, compositor or raster producer
  // failed (AGENTS.md 1.5 PageError); every later call reports it.
  const stopped = /Page \d+\/\d+ stopped[^\n]*/.exec(String(e.message));
  if (stopped) return new Crash(`page stopped: ${stopped[0].slice(0, 300)}`);
  if (/CDP connection closed|Runtime\.evaluate timeout|captureScreenshot timeout/i.test(String(e.message))) {
    return new Crash(`hang: ${e.message}`);
  }
  return null;
}

async function wheelAt(d, dy, W, H) {
  const x = Math.round(W / 2), y = Math.round(H / 2);
  await d.mouse("mouseMoved", x, y);
  await sleep(30);
  await d.wheel(x, y, 0, dy);
  await sleep(250);
}

async function clickAt(d, x, y) {
  await d.mouse("mouseMoved", x, y);
  await sleep(40);
  await d.mouse("mousePressed", x, y, "left", 1);
  await sleep(40);
  await d.mouse("mouseReleased", x, y, "left", 1);
}

// Runs the journey in one browser. `plan` is null for the first Edge run,
// which fills it in; later runs follow it.
async function runJourney(d, site, plan, label, siteDir, args) {
  const W = args.width, H = args.height;
  const checks = [];
  const result = { label, checks, crash: null, plan: null };
  const check = async (name, info = {}) => {
    let data = null, error = null, png = null;
    try { await settle(d); } catch {}
    try {
      await ensureLib(d);
      data = await evaluateRetry(d, `window.__sj.check(${args.boxCap})`);
    } catch (e) {
      const c = classifyFailure(d, e);
      if (c) throw c;
      error = `probe: ${e.message}`;
    }
    try {
      png = await d.screenshot();
      fs.writeFileSync(path.join(siteDir, `${name}_${label}.png`), png);
    } catch (e) {
      const c = classifyFailure(d, e);
      if (c) throw c;
      error = (error ? error + "; " : "") + `screenshot: ${e.message}`;
    }
    const errors = [...(data?.errors || []).map(t => ({ source: "page", text: t })), ...d.takeErrors()];
    checks.push({ name, info, state: data?.state || null, boxes: data?.boxes || null, errors, error, png });
    process.stderr.write(".");
  };
  const making = plan === null;
  if (making) plan = { scrollSteps: 0, clickables: [], input: null, link: null };
  try {
    // 1. load
    let info;
    try { info = await load(d, site.url); } catch (e) {
      const c = classifyFailure(d, e);
      if (c) throw c;
      result.loadError = String(e.message || e);
      return result;
    }
    result.finalUrl = info.href;
    await check("00_load", info);
    // 2. scroll down / back up
    if (making) {
      const m = await evaluateRetry(d, "[document.documentElement.scrollHeight, innerHeight]");
      plan.scrollSteps = Math.max(0, Math.min(15, Math.ceil((m[0] - m[1]) / m[1])));
    }
    for (let i = 1; i <= plan.scrollSteps; i++) {
      await wheelAt(d, H, W, H);
      await check(`scroll_${String(i).padStart(2, "0")}`, { dy: H });
    }
    if (plan.scrollSteps) {
      for (let i = 0; i <= plan.scrollSteps; i++) await wheelAt(d, -H, W, H);
      await check("top", { dy: -H, steps: plan.scrollSteps + 1 });
    }
    // 3. clickables
    if (making) {
      await ensureLib(d);
      plan.clickables = await evaluateRetry(d, `window.__sj.clickables(${args.maxClicks})`);
    }
    for (let i = 0; i < plan.clickables.length; i++) {
      const c = plan.clickables[i];
      const name = `click_${String(i + 1).padStart(2, "0")}`;
      const cinfo = { key: c.key, label: c.label };
      await ensureLib(d);
      const pre = await evaluateRetry(d, "window.__sj.sig()");
      cinfo.pre = JSON.parse(pre);
      const k = JSON.stringify(c.key);
      const p = await evaluateRetry(d, `window.__sj.prepare(${k})`);
      cinfo.found = p.found; cinfo.scroll = p.scroll;
      let t = null;
      if (p.found) {
        await settle(d);
        t = await evaluateRetry(d, `window.__sj.target(${k})`);
        Object.assign(cinfo, { point: [t.x, t.y], inViewport: t.inViewport, hitOk: t.hitOk, hit: t.hit });
        if (t.inViewport) {
          await clickAt(d, t.x, t.y);
          await sleep(400);
        }
      }
      await check(name, cinfo);
      // Undo: Escape; if state persists, click again; if still, reload.
      const undo = [];
      let post = null;
      try { await ensureLib(d); post = await d.evaluate("window.__sj.sig()"); } catch {}
      const preHref = JSON.parse(pre)[0];
      const navigated = post === null || JSON.parse(post)[0].split("#")[0] !== preHref.split("#")[0];
      if (navigated) {
        undo.push("reload(navigated)");
        await load(d, site.url);
      } else if (post !== pre) {
        undo.push("escape");
        await pressKey(d, "Escape");
        await settle(d);
        post = await evaluateRetry(d, "window.__sj.sig()");
        if (post !== pre && t && t.inViewport) {
          undo.push("reclick");
          const t2 = await evaluateRetry(d, `window.__sj.target(${k})`);
          if (t2.found && t2.inViewport) { await clickAt(d, t2.x, t2.y); await sleep(300); }
          await settle(d);
          try { await ensureLib(d); post = await d.evaluate("window.__sj.sig()"); } catch { post = null; }
        }
        if (post !== pre) { undo.push("reload"); await load(d, site.url); }
      }
      checks[checks.length - 1].info.undo = undo;
    }
    // 4. text input + Tab order
    if (making) plan.input = await evaluateRetry(d, "window.__sj.firstInput()");
    const iinfo = { key: plan.input?.key || null };
    if (plan.input) {
      const k = JSON.stringify(plan.input.key);
      const p = await evaluateRetry(d, `window.__sj.prepare(${k})`);
      iinfo.found = p.found; iinfo.scroll = p.scroll;
      if (p.found) {
        await settle(d);
        const t = await evaluateRetry(d, `window.__sj.target(${k})`);
        Object.assign(iinfo, { point: [t.x, t.y], inViewport: t.inViewport, hitOk: t.hitOk, hit: t.hit });
        if (t.inViewport) {
          await clickAt(d, t.x, t.y);
          await sleep(150);
          for (const ch of "hello") { await pressKey(d, ch); await sleep(30); }
          await sleep(300);
        }
      }
    }
    await check("input", iinfo);
    const focus = [];
    for (let i = 0; i < 10; i++) {
      await pressKey(d, "Tab");
      await sleep(120);
      let k = null;
      try { await ensureLib(d); k = await d.evaluate("window.__sj.state(true).active"); } catch (e) {
        const c = classifyFailure(d, e);
        if (c) throw c;
        k = `error: ${e.message}`.slice(0, 80);
      }
      focus.push(k);
    }
    result.focusOrder = focus;
    await check("tab", { focus });
    // 5. hover the first link
    if (making) plan.link = await evaluateRetry(d, "window.__sj.firstLink()");
    const hinfo = { key: plan.link?.key || null };
    if (plan.link) {
      const k = JSON.stringify(plan.link.key);
      const p = await evaluateRetry(d, `window.__sj.prepare(${k})`);
      hinfo.found = p.found; hinfo.scroll = p.scroll;
      if (p.found) {
        await settle(d);
        const t = await evaluateRetry(d, `window.__sj.target(${k})`);
        Object.assign(hinfo, { point: [t.x, t.y], inViewport: t.inViewport, hitOk: t.hitOk, hit: t.hit });
        if (t.inViewport) { await d.mouse("mouseMoved", t.x, t.y); await sleep(400); }
      }
    }
    await check("hover", hinfo);
  } catch (e) {
    const c = e instanceof Crash ? e : classifyFailure(d, e);
    if (c) {
      result.crash = String(c.message);
    } else {
      result.journeyError = String(e.stack || e.message || e).slice(0, 600);
    }
  } finally {
    result.plan = plan;
  }
  return result;
}

async function runBrowser(kind, label, site, plan, siteDir, args) {
  const make = () => (kind === "rechrom"
    ? new RechromDriver(path.resolve(args.rechrom), args.width, args.height, siteDir, label, { cdpTimeoutMs: 25000 })
    : new EdgeDriver(args.edge, args.width, args.height, siteDir, label, { disableSmoothScrolling: true, collectErrors: true }));
  let d = make();
  const started = Date.now();
  let result;
  try {
    // One launch retry: a browser failing before it serves DevTools is an
    // environment hiccup, not a page result.
    try { await d.launch(); } catch (e) {
      process.stderr.write(` [${label} launch retry: ${e.message}]`);
      await d.close();
      await sleep(2000);
      d = make();
      await d.launch();
    }
    result = await runJourney(d, site, plan, label, siteDir, args);
  } catch (e) {
    result = { label, checks: [], crash: kind === "rechrom" ? `launch: ${e.message}` : null,
      loadError: kind === "edge" ? `launch: ${e.message}` : undefined, plan };
  } finally {
    await d.close();
  }
  if (kind === "rechrom") result.stderrDiagnostics = d.diagnostics();
  result.seconds = Math.round((Date.now() - started) / 100) / 10;
  process.stderr.write(` [${label} ${result.seconds}s${result.crash ? " CRASH" : ""}${result.loadError ? " LOADERR" : ""}]\n`);
  return result;
}

// ---------------------------------------------------------------- comparison

// Fields that judge the interaction of each step kind; every other state
// difference is a consequence of layout (e.g. the :hover chain after a
// wheel step, or the focused element left over from Tab at the hover step).
const STEP_FIELDS = {
  click: ["href", "active", "activeValue", "effect", "target", "undo"],
  input: ["href", "active", "activeValue", "target"],
  tab: ["href", "focusOrder"],
  hover: ["href", "hover", "target"],
  other: ["href"],
};
const stepKind = name => (/^click_/.test(name) ? "click" : STEP_FIELDS[name] ? name : "other");

function flattenState(s) {
  const out = {};
  if (!s) return out;
  for (const [k, v] of Object.entries(s)) {
    if ((k === "aria" || k === "effect") && v && typeof v === "object") {
      for (const [p, val] of Object.entries(v)) out[k === "aria" ? `aria[${p}]` : `effect.${p}`] = val;
    } else out[k] = v;
  }
  return out;
}

function sameField(field, a, b) {
  if (typeof a === "number" && typeof b === "number") {
    if (field === "visibleCount") return Math.abs(a - b) <= Math.max(5, 0.05 * Math.max(a, b));
    return Math.abs(a - b) <= 2;
  }
  return JSON.stringify(a ?? null) === JSON.stringify(b ?? null);
}

// A state field's key without its element ids (`#id` selector parts).
const IdFreeField = f => f.replace(/#[^:>\]\s.]+/g, "");

// `rename` maps a flattened field key before comparison (per-load ids).
function stateDiffs(A, B, rename = k => k) {
  const renamed = S => Object.fromEntries(Object.entries(flattenState(S)).map(([k, v]) => [rename(k), v]));
  const fa = renamed(A), fb = renamed(B);
  const out = [];
  for (const k of new Set([...Object.keys(fa), ...Object.keys(fb)])) {
    // An unsupported selector (:popover-open, :hover) is reported once per
    // site, not as a difference at every step.
    if (fa[k] === "unsupported" || fb[k] === "unsupported") continue;
    if (!sameField(k, fa[k], fb[k])) out.push({ field: k, a: fa[k] ?? null, b: fb[k] ?? null });
  }
  return out;
}

const fieldClass = (step, f) => (STEP_FIELDS[stepKind(step)].includes(f.replace(/[\[.].*$/, "")) ? "interaction" : "layout");

function boxDelta(a, b) { return [b[0] - a[0], b[1] - a[1], b[2] - a[2], b[3] - a[3]]; }
const boxDiffers = d => d.some(v => Math.abs(v) > 2);

function ancestors(key) {
  const out = [];
  let i = key.lastIndexOf(">");
  while (i > 0) { out.push(key.slice(0, i)); i = key.lastIndexOf(">", i - 1); }
  return out;
}

// Edge-vs-Edge box noise: keys present in one run only or moved > 2px.
function boxNoise(A, B, into) {
  if (!A || !B) return;
  for (const k of new Set([...Object.keys(A), ...Object.keys(B)])) {
    if (!A[k] || !B[k] || boxDiffers(boxDelta(A[k], B[k]))) into.add(k);
  }
}

// Rechrom (R) vs Edge (E) boxes, noise keys excluded. Differences are
// reported root-most: an element whose nearest differing ancestor moved by
// the same offset is a descendant of that difference, not a new one.
function compareBoxes(E, R, noise) {
  const out = { missing: 0, extra: 0, differ: 0, rootDiffer: 0, top: [], missingTop: [], extraTop: [] };
  if (!E || !R) return out;
  const diffs = new Map();
  const missing = [], extra = [];
  for (const k of Object.keys(E)) {
    if (noise.has(k)) continue;
    if (!R[k]) { missing.push(k); continue; }
    const d = boxDelta(E[k], R[k]);
    if (boxDiffers(d)) diffs.set(k, d);
  }
  for (const k of Object.keys(R)) if (!E[k] && !noise.has(k)) extra.push(k);
  out.missing = missing.length; out.extra = extra.length; out.differ = diffs.size;
  const roots = [];
  for (const [k, d] of diffs) {
    let inherited = false;
    for (const a of ancestors(k)) {
      const ad = diffs.get(a);
      if (ad && Math.abs(ad[0] - d[0]) <= 2 && Math.abs(ad[1] - d[1]) <= 2) { inherited = true; break; }
    }
    if (!inherited) roots.push([k, d]);
  }
  out.rootDiffer = roots.length;
  roots.sort((x, y) => Math.max(...y[1].map(Math.abs)) - Math.max(...x[1].map(Math.abs)) ||
    (E[y[0]][2] * E[y[0]][3]) - (E[x[0]][2] * E[x[0]][3]));
  out.top = roots.slice(0, 20).map(([k, d]) => ({ key: k, cls: E[k][4] || "", edge: E[k].slice(0, 4), rechrom: R[k].slice(0, 4), delta: d }));
  const rootOnly = (list, set) => list.filter(k => !ancestors(k).some(a => set.has(a)));
  const ms = new Set(missing), es = new Set(extra);
  out.missingRoots = rootOnly(missing, ms).length;
  out.extraRoots = rootOnly(extra, es).length;
  out.missingTop = rootOnly(missing, ms).slice(0, 10).map(k => ({ key: k, cls: E[k][4] || "", edge: E[k].slice(0, 4) }));
  out.extraTop = rootOnly(extra, es).slice(0, 10).map(k => ({ key: k, cls: R[k][4] || "", rechrom: R[k].slice(0, 4) }));
  return out;
}

function dilate(mask, w, h, r) {
  const tmp = new Uint8Array(mask.length), out = new Uint8Array(mask.length);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      if (!mask[y * w + x]) continue;
      for (let dx = Math.max(0, x - r); dx <= Math.min(w - 1, x + r); dx++) tmp[y * w + dx] = 1;
    }
  }
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      if (!tmp[y * w + x]) continue;
      for (let dy = Math.max(0, y - r); dy <= Math.min(h - 1, y + r); dy++) out[dy * w + x] = 1;
    }
  }
  return out;
}

const normErr = t => String(t).replace(/\d+/g, "N").replace(/\s+/g, " ").trim().slice(0, 160);

// Per run: location.href relative to the run's own loaded URL (a redirect
// difference at load is reported once, not at every step), and for each click
// its effect: what the click changed between the pre-click signature and the
// post-click state (aria-expanded values, open details/dialogs/popovers).
// Comparing effects instead of absolute values keeps DOM differences that
// exist before the click out of the click verdict.
function normalizeRun(r) {
  if (!r || r.normalized) return;
  r.normalized = true;
  const loadHref = r.checks.find(c => c.name === "00_load")?.state?.href;
  r.loadHref = loadHref;
  const rel = h => (h == null ? h : h.replace(/#$/, "") === loadHref?.replace(/#$/, "") ? "(loaded url)" : h);
  for (const c of r.checks) {
    if (c.state) c.state.href = rel(c.state.href);
    const pre = c.info?.pre;
    if (!pre) continue;
    delete c.info.pre;
    if (!c.state) continue;
    const [, aria, details, dialogs, popovers] = pre;
    const eff = {};
    for (const k of new Set([...Object.keys(aria || {}), ...Object.keys(c.state.aria || {})])) {
      if ((aria || {})[k] !== (c.state.aria || {})[k]) eff[`aria[${k}]`] = `${(aria || {})[k] ?? "-"}->${(c.state.aria || {})[k] ?? "-"}`;
    }
    for (const [name, before, after] of [["details", details, c.state.openDetails], ["dialog", dialogs, c.state.openDialogs],
      ["popover", popovers, c.state.popovers]]) {
      if (!Array.isArray(before) || !Array.isArray(after)) continue;
      for (const p of after) if (!before.includes(p)) eff[`${name}[${p}]`] = "opened";
      for (const p of before) if (!after.includes(p)) eff[`${name}[${p}]`] = "closed";
    }
    c.state.effect = eff;
  }
}

function compareSite(site, runs, siteDir, args) {
  const edge = runs.find(r => r.label === "edge");
  const others = runs.filter(r => r.label.startsWith("edge") && r.label !== "edge");
  const rechrom = runs.find(r => r.label === "rechrom");
  const res = { id: site.id, url: site.url, category: site.category || "", finalUrl: edge?.finalUrl || null,
    plan: edge?.plan || null, runs: {}, steps: [], verdict: null, issues: [] };
  for (const r of runs) {
    res.runs[r.label] = { seconds: r.seconds, checks: r.checks.length, crash: r.crash, loadError: r.loadError,
      journeyError: r.journeyError, finalUrl: r.finalUrl, focusOrder: r.focusOrder,
      stderrDiagnostics: r.stderrDiagnostics };
  }
  if (!edge || edge.loadError || !edge.checks.length) {
    res.verdict = "edge-failed";
    res.issues.push(`Edge could not load: ${edge?.loadError || edge?.journeyError || "no checks"}`);
    return res;
  }
  for (const r of runs) normalizeRun(r);
  const byName = r => new Map((r?.checks || []).map(c => [c.name, c]));
  const E = byName(edge), R = byName(rechrom), O = others.map(byName);
  let interaction = 0, layout = 0, pixel = 0, errorsOnly = 0;
  for (const [name, ec] of E) {
    const rc = R.get(name);
    const step = { name, edge: { info: ec.info, error: ec.error }, rechrom: rc ? { info: rc.info, error: rc.error } : null };
    // noise
    const noiseFields = new Set(), noiseBoxes = new Set();
    let mask = null, noisePixels = 0, ew = 0, eh = 0;
    const ei = ec.png ? decodePng(ec.png) : null;
    if (ei) { ew = ei.width; eh = ei.height; }
    for (const o of O) {
      const oc = o.get(name);
      if (!oc) { step.noiseMissing = true; continue; }
      for (const d of stateDiffs(ec.state, oc.state)) noiseFields.add(d.field);
      boxNoise(ec.boxes, oc.boxes, noiseBoxes);
      if (ei && oc.png) {
        const m = diffMask(ei, decodePng(oc.png));
        if (m) {
          for (let i = 0; i < m.length; i++) noisePixels += m[i];
          mask = mask ? mask.map((v, i) => v | m[i]) : m;
        }
      }
    }
    step.noise = { pixels: noisePixels, fields: [...noiseFields], boxes: noiseBoxes.size };
    if (!rc) { step.missingInRechrom = true; res.steps.push(step); continue; }
    // pixels
    try {
      step.pixels = pixelDiff(rc.png, ei, path.join(siteDir, `${name}_diff.png`), mask ? dilate(mask, ew, eh, 2) : null);
    } catch (e) { step.pixels = { error: String(e.message || e) }; }
    // state. A field keyed by an element id that differs between the two
    // Edge runs is keyed by an id the page generates per load (pagefind's
    // `dialog#pagefind-modal-xxx-yyy`): such fields are compared with the
    // ids removed, and the Edge-vs-Edge noise is taken again under that key.
    const perLoad = new Set([...noiseFields].filter(f => IdFreeField(f) !== f).map(IdFreeField));
    const rename = k => (perLoad.has(IdFreeField(k)) ? IdFreeField(k) : k);
    const renamedNoise = new Set();
    for (const o of O) {
      const oc = o.get(name);
      if (oc) for (const d of stateDiffs(ec.state, oc.state, rename)) renamedNoise.add(d.field);
    }
    const sd = stateDiffs(ec.state, rc.state, rename).filter(d => !renamedNoise.has(d.field));
    step.state = sd.map(d => ({ field: d.field, class: fieldClass(name, d.field), edge: d.a, rechrom: d.b }));
    // control resolution
    const ctl = [];
    for (const f of ["found", "inViewport", "hitOk"]) {
      // Viewport and hit-test are compared only for controls both browsers found.
      if (f !== "found" && !(ec.info?.found && rc.info?.found)) continue;
      if (rc.info?.[f] === "unsupported" || O.some(o => o.get(name)?.info?.[f] !== ec.info?.[f])) continue;
      if (ec.info?.[f] !== undefined && ec.info[f] !== rc.info?.[f]) ctl.push({ field: `target.${f}`, class: fieldClass(name, "target"), edge: ec.info[f], rechrom: rc.info?.[f] ?? null });
    }
    if (JSON.stringify(ec.info?.undo || []) !== JSON.stringify(rc.info?.undo || []) &&
        !O.some(o => JSON.stringify(o.get(name)?.info?.undo || []) !== JSON.stringify(ec.info?.undo || []))) {
      ctl.push({ field: "undo", class: "interaction", edge: ec.info?.undo, rechrom: rc.info?.undo });
    }
    if (name === "tab") {
      // null = focus left the document (Edge moves it to the browser UI at the
      // end of the page; Rechrom wraps inside the page). The order of page
      // elements is compared with those entries removed; the wrap is reported
      // separately.
      const pageOnly = f => (f || []).filter(k => k !== null);
      const ef = pageOnly(ec.info.focus), rf = pageOnly(rc.info.focus);
      const n = Math.min(ef.length, rf.length);
      const masked = new Set();
      for (const o of O) {
        const of = pageOnly(o.get(name)?.info?.focus);
        ef.forEach((k, i) => { if (of[i] !== k) masked.add(i); });
      }
      const diffIdx = [...Array(n).keys()].filter(i => !masked.has(i) && ef[i] !== rf[i]);
      if (diffIdx.length) ctl.push({ field: "focusOrder", class: "interaction", edge: ef, rechrom: rf, at: diffIdx });
      const leaves = f => (f || []).includes(null);
      if (leaves(ec.info.focus) !== leaves(rc.info.focus) && O.every(o => leaves(o.get(name)?.info?.focus) === leaves(ec.info.focus))) {
        ctl.push({ field: "focusLeavesDocument", class: "layout", edge: leaves(ec.info.focus), rechrom: leaves(rc.info.focus) });
      }
    }
    step.state.push(...ctl);
    // boxes
    step.boxes = compareBoxes(ec.boxes, rc.boxes, noiseBoxes);
    // errors only in Rechrom (same in-page recorder in both; stderr lines are Rechrom-only by nature)
    const edgeErr = new Set(ec.errors.map(e => normErr(e.text)));
    for (const o of O) for (const e of o.get(name)?.errors || []) edgeErr.add(normErr(e.text));
    step.rechromOnlyErrors = rc.errors.filter(e => !edgeErr.has(normErr(e.text))).map(e => `${e.source}: ${e.text}`);
    step.edgeErrors = ec.errors.length;
    // step class
    const inter = step.state.filter(d => d.class === "interaction");
    const lay = step.state.filter(d => d.class === "layout");
    step.interactionDiffs = inter.length;
    step.layoutStateDiffs = lay.length;
    step.layoutDiff = lay.length > 0 || step.boxes.rootDiffer > 0 || step.boxes.missingRoots > 0 || step.boxes.extraRoots > 0;
    step.pixelDiff = !step.pixels.error && step.pixels.changed_pixels / step.pixels.total_pixels > args.pixelThreshold;
    if (step.pixels.error) step.pixelDiff = true;
    if (inter.length) interaction++;
    if (step.layoutDiff) layout++;
    if (step.pixelDiff) pixel++;
    if (step.rechromOnlyErrors.length) errorsOnly++;
    res.steps.push(step);
  }
  const rr = res.runs.rechrom;
  res.loadHref = { edge: edge.loadHref, rechrom: rechrom?.loadHref };
  if (rechrom?.loadHref && edge.loadHref !== rechrom.loadHref) res.issues.push(`URL after load: edge=${edge.loadHref} rechrom=${rechrom.loadHref}`);
  const missingSteps = res.steps.filter(s => s.missingInRechrom).length;
  if (!rechrom) res.verdict = "edge-only";
  else if (rechrom.crash) res.verdict = "crash";
  else if (rechrom.loadError) { res.verdict = "crash"; res.issues.push(`Rechrom load error: ${rechrom.loadError}`); }
  else if (interaction) res.verdict = "interaction-diff";
  else if (layout) res.verdict = "layout-diff";
  else if (pixel) res.verdict = "pixel-diff";
  else res.verdict = "pass";
  if (rechrom?.crash) res.issues.push(`crash: ${rechrom.crash}${rr?.stderrDiagnostics?.length ? " | " + rr.stderrDiagnostics[0] : ""}`);
  if (rechrom?.journeyError) res.issues.push(`Rechrom journey error: ${rechrom.journeyError.split("\n")[0]}`);
  if (missingSteps) res.issues.push(`${missingSteps} step(s) missing in Rechrom`);
  res.counts = { steps: res.steps.length, interaction, layout, pixel, rechromOnlyErrorSteps: errorsOnly, missingSteps };
  // headline issues
  for (const s of res.steps) {
    for (const d of s.state || []) {
      if (d.class === "interaction") {
        res.issues.push(`${s.name}${s.edge.info?.label ? ` "${s.edge.info.label}"` : ""}: ${d.field} edge=${short(d.edge)} rechrom=${short(d.rechrom)}`);
      }
    }
  }
  const load = res.steps.find(s => s.name === "00_load");
  const nonRoot = load?.boxes?.top?.filter(b => b.key !== "html") || [];
  if (nonRoot.length) {
    const t = nonRoot[0];
    res.issues.push(`load: ${load.boxes.rootDiffer} root box diffs, largest ${t.key}${t.cls ? " ." + t.cls : ""} delta ${t.delta.join(",")}`);
  }
  const sh = res.steps.map(s => (s.state || []).find(d => d.field === "scrollHeight")).find(Boolean);
  if (sh) res.issues.push(`scrollHeight edge=${sh.edge} rechrom=${sh.rechrom}`);
  const unsupported = new Set();
  for (const c of rechrom?.checks || []) {
    for (const [k, v] of Object.entries(c.state || {})) if (v === "unsupported") unsupported.add(k);
  }
  for (const c of rechrom?.checks || []) {
    if (c.info?.hitOk === "unsupported") unsupported.add("document.elementFromPoint");
    if (String(c.info?.scroll || "").startsWith("unsupported:")) unsupported.add("Element.scrollIntoView");
  }
  if (unsupported.size) res.issues.push(`Rechrom lacks: ${[...unsupported].join(", ")}`);
  const errs = new Set(res.steps.flatMap(s => s.rechromOnlyErrors || []));
  if (errs.size) res.issues.push(`${errs.size} Rechrom-only error(s), e.g. ${[...errs][0].slice(0, 160)}`);
  res.issues = res.issues.slice(0, 25);
  return res;
}

function short(v) {
  const s = JSON.stringify(v ?? null);
  return s.length > 90 ? s.slice(0, 87) + "..." : s;
}

// ---------------------------------------------------------------- report

const esc = s => String(s ?? "").replace(/[&<>"]/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));

// Groups the per-site findings into distinct problems across sites, each with
// the sites and steps that show it.
function aggregateProblems(results) {
  const groups = new Map();
  const add = (problem, site, evidence) => {
    if (!groups.has(problem)) groups.set(problem, { problem, sites: new Set(), evidence: [] });
    const g = groups.get(problem);
    g.sites.add(site);
    if (g.evidence.length < 12) g.evidence.push(`${site}: ${evidence}`);
  };
  const normMsg = t => String(t).replace(/https?:\/\/\S+/g, "<url>").replace(/\{.*"message":"([^"]*)".*/, "$1")
    .replace(/\d+/g, "N").slice(0, 120);
  for (const r of results) {
    const rr = r.runs?.rechrom;
    if (rr?.crash) add(`crash/hang: ${normMsg(rr.crash)}`, r.id, `${rr.crash} ${(rr.stderrDiagnostics || [])[0] || ""}`.slice(0, 300));
    if (rr?.loadError) add(`Rechrom load error: ${normMsg(rr.loadError)}`, r.id, rr.loadError);
    if (r.loadHref && r.loadHref.edge !== r.loadHref.rechrom && r.loadHref.rechrom) add("URL after load differs (redirect/history)", r.id, `edge=${r.loadHref.edge} rechrom=${r.loadHref.rechrom}`);
    if (rr?.journeyError) add(`journey error: ${normMsg(rr.journeyError.split("\n")[0])}`, r.id, rr.journeyError.split("\n")[0]);
    for (const i of r.issues || []) if (i.startsWith("Rechrom lacks: ")) for (const api of i.slice(15).split(", ")) add(`missing API: ${api}`, r.id, i);
    for (const s of r.steps || []) {
      for (const e of s.rechromOnlyErrors || []) {
        const m = /"message":"([^"]*)"/.exec(e);
        add(`Rechrom-only error: ${normMsg(m ? m[1] : e)}`, r.id, `${s.name}: ${e.slice(0, 200)}`);
      }
      for (const d of s.state || []) {
        const label = s.edge?.info?.label ? ` "${s.edge.info.label}"` : "";
        if (d.field === "target.found" && d.rechrom === false) add("control/link from Edge not found in Rechrom DOM", r.id, `${s.name}${label} ${s.edge?.info?.key}`);
        else if (d.class === "interaction" && d.field === "target.inViewport") add("target not in viewport after scrolling it into view", r.id, `${s.name}${label} edge=${d.edge} rechrom=${d.rechrom}`);
        else if (d.class === "interaction" && d.field === "target.hitOk") add("hit test at the control's centre differs (elementFromPoint)", r.id, `${s.name}${label}`);
        else if (d.class === "interaction" && d.field.startsWith("effect.")) {
          const what = d.field.slice(7).replace(/\[.*$/, "");
          const kind = d.rechrom == null ? "changed in Edge but not in Rechrom" : d.edge == null ? "changed only in Rechrom" : "changed differently";
          add(`click effect on ${what === "aria" ? "aria-expanded" : what} ${kind}`, r.id, `${s.name}${label} ${d.field.slice(7, 110)} edge=${d.edge} rechrom=${d.rechrom}`);
        }
        else if (d.class === "interaction" && d.field === "focusOrder") add("Tab focus order differs", r.id, `edge=${short(d.edge)} rechrom=${short(d.rechrom)}`);
        else if (d.class === "interaction" && d.field === "active") add(`focused element after ${s.name.replace(/_\d+$/, "")} differs`, r.id, `${s.name}${label} edge=${d.edge} rechrom=${d.rechrom}`);
        else if (d.class === "interaction" && d.field === "activeValue" && s.name === "input") add("typed text in the input differs", r.id, `edge=${short(d.edge)} rechrom=${short(d.rechrom)}`);
        else if (d.class === "interaction" && d.field === "href") add("click navigated differently", r.id, `${s.name}${label} edge=${d.edge} rechrom=${d.rechrom}`);
        else if (s.name === "hover" && d.field === "hover") add(":hover chain over the first link differs", r.id, `edge=${short(d.edge)} rechrom=${short(d.rechrom)}`);
        else if (d.field === "focusLeavesDocument") add("Tab at the end of the page: Edge moves focus out of the document, Rechrom does not (or vice versa)", r.id, `edge=${d.edge} rechrom=${d.rechrom}`);
        else if (d.class === "interaction" && d.field === "undo") add("click could not be undone the same way (state persisted)", r.id, `${s.name}${label} edge=${short(d.edge)} rechrom=${short(d.rechrom)}`);
      }
    }
    const load = (r.steps || []).find(s => s.name === "00_load");
    const vc = load && (load.state || []).find(d => d.field === "visibleCount");
    if (vc && typeof vc.edge === "number" && vc.rechrom < 0.5 * vc.edge) {
      add("page content largely missing in Rechrom at load (under half the visible elements)", r.id, `visible elements edge=${vc.edge} rechrom=${vc.rechrom}`);
    }
    const sh = load && (load.state || []).find(d => d.field === "scrollHeight");
    if (sh && typeof sh.edge === "number") {
      const ratio = sh.rechrom / sh.edge;
      add(ratio > 1 ? "page taller in Rechrom (scrollHeight at load)" : "page shorter in Rechrom (scrollHeight at load)", r.id,
        `edge=${sh.edge} rechrom=${sh.rechrom} (x${ratio.toFixed(2)})`);
    }
    if (load?.boxes) {
      const html = load.boxes.top.find(b => b.key === "html");
      if (html && html.rechrom[2] === 1280 && html.rechrom[3] === 720 && html.edge[3] !== 720) {
        add("root <html> getBoundingClientRect is the viewport (1280x720), not the document box", r.id, `edge=${html.edge.join(",")} rechrom=${html.rechrom.join(",")}`);
      }
      for (const b of load.boxes.top.filter(b => b.key !== "html").slice(0, 2)) {
        const kind = b.delta[2] || b.delta[3] ? "size" : "position";
        add(`element ${kind} differs at load`, r.id, `${b.key.split(">").slice(-2).join(">")} .${b.cls} delta ${b.delta.join(",")}`);
      }
    }
    if (load?.pixels?.error) add(`screenshot comparison failed: ${load.pixels.error}`, r.id, JSON.stringify(load.pixels));
  }
  return [...groups.values()].map(g => ({ problem: g.problem, count: g.sites.size, sites: [...g.sites], evidence: g.evidence }))
    .sort((a, b) => b.count - a.count);
}

function writeReport(outDir, results, args) {
  const report = { generated: new Date().toISOString(), viewport: [args.width, args.height],
    verdicts: {}, problems: aggregateProblems(results), sites: results.map(r => ({ id: r.id, url: r.url, category: r.category, verdict: r.verdict,
      counts: r.counts, issues: r.issues, runs: r.runs })) };
  for (const r of results) report.verdicts[r.verdict] = (report.verdicts[r.verdict] || 0) + 1;
  fs.writeFileSync(path.join(outDir, "report.json"), JSON.stringify(report, null, 1));
  const color = { pass: "#cfc", "pixel-diff": "#ffd", "layout-diff": "#fdb", "interaction-diff": "#fbb", crash: "#f88", "edge-failed": "#ddd", "edge-only": "#ddd" };
  const img = (id, file) => fs.existsSync(path.join(outDir, id, file))
    ? `<a href="${esc(id)}/${esc(file)}"><img loading="lazy" src="${esc(id)}/${esc(file)}" width="200"></a>` : "<span class=na>-</span>";
  let html = `<!DOCTYPE html><html><head><meta charset="utf-8"><title>Rechrom site journey</title><style>
body{font:13px system-ui,sans-serif;margin:16px}table{border-collapse:collapse;margin-bottom:16px}td,th{border:1px solid #bbb;padding:3px 6px;vertical-align:top}
th{background:#eee}code{font-size:11px}.na{color:#999}details{margin:6px 0}summary{cursor:pointer;font-weight:600}.small{font-size:11px;color:#444}
</style></head><body><h1>Rechrom vs Edge site journey</h1><p>${esc(report.generated)}, viewport ${args.width}x${args.height}, DPR 1.
Verdicts: ${Object.entries(report.verdicts).map(([k, v]) => `${esc(k)} ${v}`).join(", ")}.</p>
<table><tr><th>site</th><th>verdict</th><th>steps</th><th>interaction</th><th>layout</th><th>pixel</th><th>Rechrom-only errors</th><th>time R/E s</th><th>top issues</th></tr>`;
  for (const r of results) {
    const c = r.counts || {};
    html += `<tr><td><a href="#${esc(r.id)}">${esc(r.id)}</a><div class=small><a href="${esc(r.url)}">${esc(r.url)}</a></div></td>
<td style="background:${color[r.verdict] || "#fff"}">${esc(r.verdict)}</td><td>${c.steps ?? "-"}</td><td>${c.interaction ?? "-"}</td><td>${c.layout ?? "-"}</td><td>${c.pixel ?? "-"}</td><td>${c.rechromOnlyErrorSteps ?? "-"}</td>
<td>${esc(r.runs?.rechrom?.seconds ?? "-")}/${esc(r.runs?.edge?.seconds ?? "-")}</td><td class=small>${(r.issues || []).slice(0, 6).map(esc).join("<br>")}</td></tr>`;
  }
  html += "</table><h2>Problems across sites</h2><table><tr><th>problem</th><th>sites</th><th>evidence</th></tr>";
  for (const p of report.problems) {
    html += `<tr><td>${esc(p.problem)}</td><td>${p.count}: ${p.sites.map(s => `<a href="#${esc(s)}">${esc(s)}</a>`).join(", ")}</td>
<td class=small><details><summary>${p.evidence.length}</summary>${p.evidence.map(esc).join("<br>")}</details></td></tr>`;
  }
  html += "</table>";
  for (const r of results) {
    html += `<h2 id="${esc(r.id)}">${esc(r.id)} <span style="background:${color[r.verdict] || "#fff"}">${esc(r.verdict)}</span></h2>
<p class=small>${esc(r.url)} &rarr; ${esc(r.finalUrl)}; plan: ${r.plan ? `${r.plan.scrollSteps} scroll steps, ${r.plan.clickables.length} clickables, input ${esc(r.plan.input?.key || "none")}, link ${esc(r.plan.link?.key || "none")}` : "-"}</p>`;
    if (r.issues?.length) html += `<ul class=small>${r.issues.map(i => `<li>${esc(i)}</li>`).join("")}</ul>`;
    html += `<table><tr><th>step</th><th>pixels changed (noise)</th><th>boxes root diff / missing / extra (noise keys)</th><th>state diffs</th><th>Rechrom</th><th>Edge</th><th>Edge 2</th><th>diff</th></tr>`;
    for (const s of r.steps || []) {
      const px = s.pixels ? (s.pixels.error ? `ERR ${s.pixels.error}` : `${s.pixels.changed_pixels} (${s.noise.pixels})`) : "-";
      const bx = s.boxes ? `${s.boxes.rootDiffer} / ${s.boxes.missingRoots} / ${s.boxes.extraRoots} (${s.noise.boxes})` : "-";
      const st = (s.state || []).map(d => `${esc(d.field)}: ${esc(short(d.edge))} &rarr; ${esc(short(d.rechrom))}`).join("<br>");
      let topBoxes = "";
      if (s.boxes?.top?.length || s.boxes?.missingTop?.length) {
        topBoxes = `<details><summary>box diffs</summary><table class=small><tr><th>element</th><th>edge x,y,w,h</th><th>rechrom</th><th>delta</th></tr>` +
          s.boxes.top.map(b => `<tr><td><code>${esc(b.key)}</code> ${esc(b.cls)}</td><td>${b.edge.join(",")}</td><td>${b.rechrom.join(",")}</td><td>${b.delta.join(",")}</td></tr>`).join("") +
          s.boxes.missingTop.map(b => `<tr><td><code>${esc(b.key)}</code> ${esc(b.cls)}</td><td>${b.edge.join(",")}</td><td>missing</td><td></td></tr>`).join("") +
          s.boxes.extraTop.map(b => `<tr><td><code>${esc(b.key)}</code> ${esc(b.cls)}</td><td>extra</td><td>${b.rechrom.join(",")}</td><td></td></tr>`).join("") +
          `</table></details>`;
      }
      const label = s.edge.info?.label ? `<div class=small>${esc(s.edge.info.label)}</div>` : "";
      const errs = s.rechromOnlyErrors?.length ? `<div class=small style="color:#a00">${s.rechromOnlyErrors.slice(0, 3).map(esc).join("<br>")}</div>` : "";
      html += `<tr><td>${esc(s.name)}${label}${s.rechrom?.error ? `<div class=small>R: ${esc(s.rechrom.error)}</div>` : ""}</td><td>${px}</td><td>${bx}${topBoxes}</td><td class=small>${st}${errs}</td>
<td>${img(r.id, `${s.name}_rechrom.png`)}</td><td>${img(r.id, `${s.name}_edge.png`)}</td><td>${img(r.id, `${s.name}_edge2.png`)}</td><td>${img(r.id, `${s.name}_diff.png`)}</td></tr>`;
    }
    html += "</table>";
  }
  html += "</body></html>";
  fs.writeFileSync(path.join(outDir, "report.html"), html);
}

// ---------------------------------------------------------------- main

async function main() {
  const args = parseArgs(process.argv.slice(2));
  const allSites = JSON.parse(fs.readFileSync(path.resolve(args.sites), "utf8"));
  let sites = allSites;
  if (args.only) sites = sites.filter(s => args.only.includes(s.id));
  const outDir = path.resolve(args.out);
  fs.mkdirSync(outDir, { recursive: true });
  if (args.recompare) {
    // Rebuild result.json from the saved raw runs and screenshots, without
    // running a browser (for changes to the comparison).
    for (const site of sites) {
      const siteDir = path.join(outDir, site.id);
      const raw = path.join(siteDir, "runs.json.gz");
      if (!fs.existsSync(raw)) continue;
      const runs = JSON.parse(zlib.gunzipSync(fs.readFileSync(raw)).toString("utf8"));
      for (const r of runs) {
        for (const c of r.checks) {
          const f = path.join(siteDir, `${c.name}_${r.label}.png`);
          c.png = fs.existsSync(f) ? fs.readFileSync(f) : null;
        }
      }
      const res = compareSite(site, runs, siteDir, args);
      fs.writeFileSync(path.join(siteDir, "result.json"), JSON.stringify(res, null, 1));
      console.log(`${site.id.padEnd(22)} ${res.verdict.padEnd(17)} ${(res.issues[0] || "").slice(0, 140)}`);
    }
  } else if (!args.reportOnly) {
    if (!sites.length) throw new Error("no sites selected");
    for (const site of sites) {
      const siteDir = path.join(outDir, site.id);
      fs.rmSync(siteDir, { recursive: true, force: true });
      fs.mkdirSync(siteDir, { recursive: true });
      process.stderr.write(`${site.id} ${site.url}\n`);
      const runs = [];
      const first = await runBrowser("edge", "edge", site, null, siteDir, args);
      runs.push(first);
      if (!first.loadError && first.checks.length) {
        for (let i = 2; i <= args.runs; i++) runs.push(await runBrowser("edge", `edge${i}`, site, first.plan, siteDir, args));
        if (!args.edgeOnly) runs.push(await runBrowser("rechrom", "rechrom", site, first.plan, siteDir, args));
      }
      // Raw runs (states and boxes; screenshots are the PNG files) for --recompare.
      fs.writeFileSync(path.join(siteDir, "runs.json.gz"), zlib.gzipSync(JSON.stringify(runs.map(r => ({
        ...r, checks: r.checks.map(({ png, ...rest }) => rest) })))));
      const res = compareSite(site, runs, siteDir, args);
      try { fs.rmSync(path.join(siteDir, "_tmp"), { recursive: true, force: true }); } catch {}
      fs.writeFileSync(path.join(siteDir, "result.json"), JSON.stringify(res, null, 1));
      // Raw per-browser states (boxes and pixels left out) for inspection.
      fs.writeFileSync(path.join(siteDir, "states.json"), JSON.stringify(runs.map(r => ({
        label: r.label, crash: r.crash, loadError: r.loadError, journeyError: r.journeyError,
        checks: r.checks.map(({ png, boxes, ...rest }) => rest) })), null, 1));
      console.log(`${site.id.padEnd(22)} ${res.verdict.padEnd(17)} ${(res.issues[0] || "").slice(0, 140)}`);
    }
  }
  const results = [];
  for (const s of allSites) {
    const f = path.join(outDir, s.id, "result.json");
    if (fs.existsSync(f)) results.push(JSON.parse(fs.readFileSync(f, "utf8")));
  }
  writeReport(outDir, results, args);
  console.log(`report: ${path.join(outDir, "report.html")} (${results.length} sites)`);
}

main().catch(error => {
  console.error(error?.stack || String(error));
  process.exit(1);
});
