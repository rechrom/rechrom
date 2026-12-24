// Shared headless-browser drivers for the Rechrom-vs-Edge comparison tools
// (tools/interaction_compare.mjs, tools/site_journey.mjs): the Rechrom HTTP
// DevTools transport, Edge over CDP WebSocket, key-event synthesis, PNG
// decode/encode and the union-mask pixel diff of tools/pixel_diff.py.
//
// Zero dependencies: Node >= 22 (global fetch and WebSocket, zlib).

import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import { spawn } from "node:child_process";

export const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

export const DEFAULT_EDGE = "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe";

// ---------------------------------------------------------------- keys

export const KEYS = {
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

// CDP keyDown/keyUp pair for a key spec such as "Tab", "Shift+Tab", "a".
export function keyEvents(spec) {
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

export async function pressKey(driver, spec) {
  for (const event of keyEvents(spec)) {
    await driver.key(event);
    await sleep(20);
  }
}

function decodeValue(text) {
  if (text === undefined || text === "undefined") return undefined;
  return JSON.parse(text);
}

export async function evaluateRetry(driver, expression, tries = 3) {
  let last;
  for (let i = 0; i < tries; i++) {
    try { return await driver.evaluate(expression); } catch (e) {
      last = e;
      if (driver.crashed && driver.crashed()) break;
      await sleep(200);
    }
  }
  throw last;
}

// ---------------------------------------------------------------- Rechrom

// Input.dispatchWheel takes window CSS coordinates (toolbar included, see
// crates/browser/devtools WheelInjection) while mouse input takes page
// coordinates; browser_app::layout::BrowserLayout::DESKTOP.top_height() is the toolbar height.
const RECHROM_WHEEL_Y_OFFSET = Number(process.env.IC_RECHROM_WHEEL_Y_OFFSET ?? 86);

export class RechromDriver {
  constructor(exe, width, height, outDir, label, options = {}) {
    Object.assign(this, { exe, width, height, outDir, label, options });
    this.buttons = 0;
    this.stderrOffset = 0;
    this.kind = "rechrom";
  }
  async launch() {
    const scratch = path.join(this.outDir, "_tmp");
    fs.mkdirSync(scratch, { recursive: true });
    this.stderrPath = path.join(this.outDir, `${this.label}.stderr.txt`);
    this.stderr = fs.createWriteStream(this.stderrPath);
    this.proc = spawn(this.exe, [
      "--headless", "--url", "about:blank", "--width", String(this.width), "--height", String(this.height),
      "--force-device-scale-factor", "1", "--devtools-port", "0", "--force-prefers-reduced-motion",
      // Same as Edge: instant user scrolls (Settings::ScrollAnimatorEnabled).
      "--disable-smooth-scrolling",
      // Caller-supplied switches (e.g. `--user-data-dir=DIR` for a
      // persistent profile).
      ...(this.options.extraArgs || []),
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
  crashed() { return !this.proc || this.proc.exitCode !== null || this.proc.signalCode !== null; }
  exitInfo() { return this.proc ? { exitCode: this.proc.exitCode, signal: this.proc.signalCode } : null; }
  async api(method, params = {}, timeoutMs = this.options.apiTimeoutMs || 30000) {
    if (this.crashed()) throw new Error(`Rechrom process exited (${this.proc?.exitCode})`);
    let response;
    try {
      response = await fetch(this.base + "/api", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ method, params: { ...params, target_id: 1 } }),
        signal: AbortSignal.timeout(timeoutMs),
      });
    } catch (e) {
      if (e?.name === "TimeoutError") throw new Error(`Rechrom /api ${method} timeout`);
      throw e;
    }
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
  // Page.addScriptToEvaluateOnNewDocument: `source` runs in every new
  // Document's main world (main frame and iframes) before any page script.
  // Returns the identifier for removeInitScript.
  async addInitScript(source, { runImmediately = false } = {}) {
    const r = await this.api("Page.addScriptToEvaluateOnNewDocument", { source, runImmediately });
    return r.identifier;
  }
  async removeInitScript(identifier) {
    await this.api("Page.removeScriptToEvaluateOnNewDocument", { identifier });
  }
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
    // mouseWheel builds it (devtools/protocol/input_handler.cc): one
    // kPhaseBegan event carrying the delta, then a zero-delta kPhaseEnded. A
    // separate zero-delta began would be dispatched by Blink as an extra DOM
    // wheel event (MouseWheelEventManager::HandleWheelEvent).
    const p = { x: Math.max(0, x), y: Math.max(0, y + RECHROM_WHEEL_Y_OFFSET), precise: true };
    await this.api("Input.dispatchWheel", { ...p, delta_x: dx, delta_y: dy, phase: "began" });
    await this.api("Input.dispatchWheel", { ...p, delta_x: 0, delta_y: 0, phase: "ended" });
  }
  // CDP-shaped Input.dispatchTouchEvent (page coordinates, as mouse input):
  // type touchStart|touchMove|touchEnd|touchCancel; touchEnd/touchCancel take
  // an empty point list. Builds without it fail with an unknown-method error.
  async touch(type, points = []) {
    const touchPoints = points.map((p, i) => ({ x: Math.max(0, p.x), y: Math.max(0, p.y), id: p.id ?? i,
      radiusX: p.radiusX ?? 1, radiusY: p.radiusY ?? 1, force: p.force ?? 1 }));
    await this.api("Input.dispatchTouchEvent", { type, touchPoints });
  }
  // Rechrom has no touch emulation switch; its environment (maxTouchPoints,
  // pointer media) is whatever the embedding reports and is probed instead.
  async setTouchEmulation() {}
  async screenshot() {
    const r = await this.api("Page.captureScreenshot", {});
    return Buffer.from(r.data, "base64");
  }
  // Page errors and panics written to stderr since the last call, plus
  // error-level console messages (`rechrom-console-message` lines, the
  // embedder's WebLocalFrameClient::DidAddMessageToConsole), shaped as
  // EdgeDriver records Log.entryAdded errors so both compare by text.
  takeErrors() {
    try {
      const buf = fs.readFileSync(this.stderrPath);
      const text = buf.subarray(this.stderrOffset).toString("utf8");
      this.stderrOffset = buf.length;
      const errors = [];
      for (const l of text.split(/\r?\n/)) {
        const logged = l.match(/^rechrom-console-message\t(.*)$/);
        if (logged) {
          let entry = null;
          try { entry = JSON.parse(logged[1]); } catch {}
          if (entry?.level === "error") {
            errors.push({ source: `log:${entry.source}`, text: String(entry.text || "").slice(0, 300) });
          }
        } else if (/panic|rechrom-page-error|BorrowMutError|already borrowed/.test(l)) {
          errors.push({ source: "stderr", text: l.slice(0, 400) });
        }
      }
      return errors;
    } catch { return []; }
  }
  async close() {
    if (this.proc && this.proc.exitCode === null) {
      if (process.platform === "win32") {
        try { spawn("taskkill", ["/T", "/F", "/PID", String(this.proc.pid)], { stdio: "ignore" }); } catch {}
      } else {
        try { this.proc.kill(); } catch {}
      }
    }
    await new Promise(resolve => {
      if (!this.proc || this.proc.exitCode !== null || this.proc.signalCode !== null) return resolve();
      const t = setTimeout(resolve, 5000);
      this.proc.once("exit", () => { clearTimeout(t); resolve(); });
    });
    await new Promise(resolve => this.stderr ? this.stderr.end(resolve) : resolve());
  }
  diagnostics() {
    try {
      const text = fs.readFileSync(this.stderrPath, "utf8");
      return text.split(/\r?\n/).filter(l => /panic|rechrom-page-error|BorrowMutError|already borrowed/.test(l)).slice(0, 10);
    } catch { return []; }
  }
}

// ---------------------------------------------------------------- Edge

export class CDP {
  constructor(url) { this.url = url; this.nextId = 1; this.pending = new Map(); this.listeners = []; }
  async connect() {
    this.ws = new WebSocket(this.url);
    await new Promise((resolve, reject) => {
      this.ws.addEventListener("open", resolve, { once: true });
      this.ws.addEventListener("error", reject, { once: true });
    });
    this.ws.addEventListener("message", event => {
      const message = JSON.parse(event.data);
      if (!message.id) {
        for (const l of this.listeners) {
          try { l(message.method, message.params || {}, message.sessionId); } catch {}
        }
        return;
      }
      const pending = this.pending.get(message.id);
      if (!pending) return;
      this.pending.delete(message.id);
      if (message.error) pending.reject(new Error(`${pending.method}: ${JSON.stringify(message.error)}`));
      else pending.resolve(message.result || {});
    });
  }
  on(listener) { this.listeners.push(listener); }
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

// options: { disableSmoothScrolling, collectErrors }
export class EdgeDriver {
  constructor(exe, width, height, outDir, label, options = {}) {
    Object.assign(this, { exe, width, height, outDir, label, options });
    this.buttons = 0;
    this.errors = [];
    this.kind = "edge";
  }
  async launch() {
    const scratch = path.join(this.outDir, "_tmp");
    fs.mkdirSync(scratch, { recursive: true });
    this.profile = fs.mkdtempSync(path.join(this.outDir, `_profile-${this.label}-`));
    // Flags mirror tools/chrome_site_capture.mjs (software raster, sRGB,
    // DPR 1, reduced motion). Edge's Fluent overlay scrollbars are disabled so
    // scrollbars take layout space as Chromium's classic scrollbars do.
    const disabled = ["msOverlayScrollbarWinStyle", "msOverlayScrollbarWinStyleAnimation", "OverlayScrollbar",
      "msEdgeFluentOverlayScrollbar"];
    const extra = [];
    if (this.options.disableSmoothScrolling !== false) {
      // Wheel steps land at once (no scroll animation) and by their pixel
      // delta, as Rechrom's precise wheel input.
      extra.push("--disable-smooth-scrolling");
      disabled.push("PercentBasedScrolling", "WindowsScrollingPersonality");
    }
    this.proc = spawn(this.exe, [
      "--headless=new", "--remote-debugging-port=0", "--remote-allow-origins=*",
      `--user-data-dir=${this.profile}`, `--window-size=${this.width},${this.height}`,
      "--force-device-scale-factor=1", "--force-color-profile=srgb", "--disable-gpu",
      "--force-prefers-reduced-motion",
      `--disable-features=${disabled.join(",")}`,
      "--disable-background-networking", "--disable-component-update", "--disable-default-apps",
      "--disable-extensions", "--disable-sync", "--no-first-run", "--no-default-browser-check",
      "--allow-file-access-from-files", `--disk-cache-dir=${path.join(scratch, "cache")}`,
      ...extra, ...(this.options.extraArgs || []),
      "about:blank",
    ], { stdio: ["ignore", "ignore", "ignore"], env: { ...process.env, TEMP: scratch, TMP: scratch } });
    const portFile = path.join(this.profile, "DevToolsActivePort");
    const deadline = Date.now() + 30000;
    let wsUrl = null;
    while (Date.now() < deadline) {
      if (fs.existsSync(portFile)) {
        // Edge may still hold the file open while writing it (EBUSY).
        let text = "";
        try { text = fs.readFileSync(portFile, "utf8"); } catch {}
        const [port, wsPath] = text.split(/\r?\n/);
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
    this.cdp.on((method, params, sid) => {
      if (sid !== this.session) return;
      // A blocking alert/confirm/beforeunload would stall every evaluate.
      if (method === "Page.javascriptDialogOpening") {
        this.send("Page.handleJavaScriptDialog", { accept: true }).catch(() => {});
      } else if (method === "Runtime.exceptionThrown") {
        const d = params.exceptionDetails || {};
        this.errors.push({ source: "exception", text: String(d.exception?.description || d.text || "").split("\n")[0].slice(0, 300) });
      } else if (method === "Log.entryAdded" && params.entry?.level === "error") {
        this.errors.push({ source: `log:${params.entry.source}`, text: String(params.entry.text || "").slice(0, 300) });
      }
    });
    const s = (m, p) => this.cdp.request(m, p, sessionId);
    await s("Page.enable", {});
    await s("Runtime.enable", {});
    if (this.options.collectErrors) await s("Log.enable", {});
    await s("Emulation.setDeviceMetricsOverride", { width: this.width, height: this.height, deviceScaleFactor: 1, mobile: false });
    await s("Emulation.setEmulatedMedia", { media: "screen", features: [
      { name: "prefers-color-scheme", value: "light" }, { name: "prefers-reduced-motion", value: "reduce" }] });
    await s("Emulation.setFocusEmulationEnabled", { enabled: true });
    await s("Page.bringToFront", {});
  }
  crashed() { return !this.proc || this.proc.exitCode !== null; }
  exitInfo() { return this.proc ? { exitCode: this.proc.exitCode } : null; }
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
  async addInitScript(source, { runImmediately = false } = {}) {
    const r = await this.send("Page.addScriptToEvaluateOnNewDocument", { source, runImmediately });
    return r.identifier;
  }
  async removeInitScript(identifier) {
    await this.send("Page.removeScriptToEvaluateOnNewDocument", { identifier });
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
  async touch(type, points = []) {
    const touchPoints = points.map((p, i) => ({ x: p.x, y: p.y, id: p.id ?? i,
      radiusX: p.radiusX ?? 1, radiusY: p.radiusY ?? 1, force: p.force ?? 1 }));
    await this.send("Input.dispatchTouchEvent", { type, touchPoints });
  }
  // Emulation.setTouchEmulationEnabled changes what the page sees
  // (navigator.maxTouchPoints, 'ontouchstart' in window, pointer/hover media
  // queries), so callers enable it only for touch runs and reload afterwards.
  async setTouchEmulation(enabled, maxTouchPoints = 5) {
    await this.send("Emulation.setTouchEmulationEnabled", enabled ? { enabled: true, maxTouchPoints } : { enabled: false });
  }
  async screenshot() {
    const r = await this.send("Page.captureScreenshot", { format: "png", fromSurface: true, captureBeyondViewport: false });
    return Buffer.from(r.data, "base64");
  }
  takeErrors() { return this.errors.splice(0, this.errors.length); }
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
    // Always kill the process tree: a renderer or utility child can outlive
    // the browser process.
    if (process.platform === "win32") {
      await new Promise(resolve => {
        try {
          const k = spawn("taskkill", ["/T", "/F", "/PID", String(this.proc.pid)], { stdio: "ignore" });
          k.once("exit", resolve); k.once("error", resolve);
        } catch { resolve(); }
      });
    } else if (this.proc.exitCode === null) {
      try { this.proc.kill("SIGKILL"); } catch {}
    }
    await sleep(500);
    for (let i = 0; i < 10; i++) {
      try { fs.rmSync(this.profile, { recursive: true, force: true }); break; } catch { await sleep(300); }
    }
  }
  diagnostics() { return []; }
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

export function decodePng(buf) {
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
    prev = Buffer.from(cur); cur.fill(0);
  }
  return { width, height, rgba: out };
}

export function encodePngRgb(width, height, rgb) {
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

// Per-pixel union mask over every RGBA channel (1 = differs), as
// tools/pixel_diff.py. Returns null for a size mismatch.
export function diffMask(a, b) {
  if (a.width !== b.width || a.height !== b.height) return null;
  const mask = new Uint8Array(a.width * a.height);
  for (let p = 0, i = 0; p < mask.length; p++, i += 4) {
    if (a.rgba[i] !== b.rgba[i] || a.rgba[i + 1] !== b.rgba[i + 1] ||
        a.rgba[i + 2] !== b.rgba[i + 2] || a.rgba[i + 3] !== b.rgba[i + 3]) mask[p] = 1;
  }
  return mask;
}

// Union mask over every RGBA channel, as tools/pixel_diff.py; the diff image
// is the absolute RGB difference brightened 4x. `ignore` (a per-pixel mask of
// the same size) excludes pixels from the count; they are drawn dim blue.
export function pixelDiff(pngA, pngB, diffPath, ignore = null) {
  if (!pngA || !pngB) return { error: "missing screenshot" };
  const a = Buffer.isBuffer(pngA) ? decodePng(pngA) : pngA;
  const b = Buffer.isBuffer(pngB) ? decodePng(pngB) : pngB;
  if (a.width !== b.width || a.height !== b.height) {
    return { error: "size mismatch", sizes: [[a.width, a.height], [b.width, b.height]] };
  }
  let changed = 0, ignored = 0, x0 = Infinity, y0 = Infinity, x1 = -1, y1 = -1;
  const rgb = Buffer.alloc(a.width * a.height * 3);
  for (let y = 0; y < a.height; y++) {
    for (let x = 0; x < a.width; x++) {
      const p = y * a.width + x;
      const i = p * 4;
      const dr = Math.abs(a.rgba[i] - b.rgba[i]), dg = Math.abs(a.rgba[i + 1] - b.rgba[i + 1]);
      const db = Math.abs(a.rgba[i + 2] - b.rgba[i + 2]), da = Math.abs(a.rgba[i + 3] - b.rgba[i + 3]);
      if (dr | dg | db | da) {
        const o = p * 3;
        if (ignore && ignore[p]) {
          ignored++;
          rgb[o + 2] = 60;
          continue;
        }
        changed++;
        if (x < x0) x0 = x; if (y < y0) y0 = y; if (x > x1) x1 = x; if (y > y1) y1 = y;
        rgb[o] = Math.min(255, dr * 4); rgb[o + 1] = Math.min(255, dg * 4); rgb[o + 2] = Math.min(255, db * 4);
      }
    }
  }
  const result = { changed_pixels: changed, total_pixels: a.width * a.height,
    bbox: changed ? [x0, y0, x1 + 1, y1 + 1] : null };
  if (ignore) result.noise_pixels = ignored;
  if ((changed || ignored) && diffPath) fs.writeFileSync(diffPath, encodePngRgb(a.width, a.height, rgb));
  return result;
}
