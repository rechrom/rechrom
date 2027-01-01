import { memorySnapshot } from './memory.js';
import { createTextInput } from './text_input.js';
export { createTextInput };

// Use a stable origin for frame and input timestamps sent to the workers.
const timeOrigin = performance.timeOrigin;

// TextMetrics has the font box but no line gap. CSS Values §6.1.1 defines
// 1lh with line-height:normal from the first available font alone. Read the
// computed length without laying out text or inheriting the host's styles.
function fontLineHeight(canvas, { font, lang, result }) {
  let height = 0, host;
  try {
    const doc = canvas.ownerDocument;
    if (!doc?.defaultView || !doc.fonts.check(font, 'Hg')) return;
    host = doc.createElement('span');
    host.style.setProperty('display', 'none', 'important');
    const probe = doc.createElement('span');
    // Blink simple_font_data.cc:137-164 and css_to_length_conversion_data.cc:
    // 391-462. Resolve x-height and cap height with the same host font as
    // the line height. Canvas ink bounds may be snapped to whole pixels.
    probe.style.cssText = 'all:initial;display:none;height:1lh;margin-left:1ex;margin-right:1cap';
    probe.style.font = font;
    if (!probe.style.height || !probe.style.font) return;
    probe.lang = lang;
    host.attachShadow({ mode: 'closed' }).append(probe);
    canvas.append(host);
    const style = doc.defaultView.getComputedStyle(probe);
    const pixels = value => value.endsWith('px') ? parseFloat(value) : 0;
    height = Math.round(pixels(style.height));
    // Publish both fractional metrics before waking the waiting worker.
    const metrics = new Float32Array(result.buffer, 4, 2);
    metrics[0] = pixels(style.marginLeft);
    metrics[1] = pixels(style.marginRight);
  } catch {
    // Detached canvases and hosts without CSS font measurements use the box.
  } finally {
    host?.remove();
    Atomics.store(result, 0, height);
    Atomics.notify(result, 0);
  }
}

// Blink layout/inline/inline_box_state.cc:248-264 includes all fonts used
// to shape the run. Canvas TextMetrics only exposes its primary font
// (html/canvas/text_metrics.cc:101,130-139). Ask the host's line layout for
// the alphabetic baseline of each distinct character at this strike.
// The same isolated strike measures OpenType alternate half widths for
// system fonts. Keep that comparison independent of line height.
function measureFontGlyphs(canvas, { type, font, lang, scalars, result }) {
  const alternate = type === 'alternateSpacing';
  let host;
  try {
    const doc = canvas.ownerDocument;
    if (!doc?.body || !canvas.isConnected) return;
    host = doc.createElement('span');
    host.style.cssText = 'all:initial!important;display:block!important;position:fixed!important;' +
      'inset:0 auto auto 0!important;width:0!important;height:0!important;contain:strict!important;' +
      'visibility:hidden!important;pointer-events:none!important;overflow:hidden!important';
    const shadow = host.attachShadow({ mode: 'closed' });
    const group = doc.createElement('div');
    group.style.cssText = 'white-space:pre';
    group.style.font = font;
    if (!group.style.font || !doc.fonts.check(font, String.fromCodePoint(...scalars))) return;
    group.lang = lang;
    // The empty inline block marks the common alphabetic baseline.
    // Each sibling uses just one scalar and establishes its own line box.
    const baseline = doc.createElement('span');
    baseline.style.display = 'inline-block';
    group.append(baseline);
    for (const code of scalars) {
      const sample = baseline.cloneNode();
      sample.textContent = String.fromCodePoint(code);
      group.append(sample);
      if (alternate) {
        // Isolate each glyph from contextual spacing. Compare the exact
        // same face with and without halt, including host fallback.
        sample.style.textSpacingTrim = 'space-all';
        const half = sample.cloneNode(true);
        half.style.fontFeatureSettings = '"halt" 1';
        group.append(half);
      }
    }
    shadow.append(group);
    doc.body.append(host);
    const values = new Float32Array(result.buffer, 4);
    const y = baseline.getBoundingClientRect().top;
    let i = 0;
    for (let sample = baseline.nextSibling; sample; sample = sample.nextSibling) {
      const rect = sample.getBoundingClientRect();
      if (alternate) {
        sample = sample.nextSibling;
        values[i++] = sample.getBoundingClientRect().width - rect.width;
      } else {
        values[i++] = y - rect.top;
        values[i++] = rect.bottom - y;
      }
    }
  } catch {
    // The normal primary metrics remain valid if the host cannot lay out text.
  } finally {
    host?.remove();
    Atomics.store(result, 0, 1);
    Atomics.notify(result, 0);
  }
}

// The default transport only receives anonymous same-origin GETs. A custom
// transport gets one prepared HTTP exchange, including duplicate fields.
const localFetch = {
  start({ url, headers, signal }) {
    return fetch(url, { headers, signal, mode: 'same-origin', credentials: 'omit',
      redirect: 'error', referrerPolicy: 'no-referrer' });
  },
};

// HTTP field values are byte strings. Keep each occurrence separate and
// avoid the Fetch Headers constructor on the injected path (e.g. Set-Cookie).
function fields(bytes) {
  let text = '';
  for (let i = 0; i < bytes.length; i += 8192) {
    text += String.fromCharCode(...bytes.subarray(i, i + 8192));
  }
  return text.split('\n').filter(Boolean).map(line => {
    const i = line.indexOf(':');
    return [line.slice(0, i), line.slice(i + 1)];
  });
}

function encodeHeaders(headers, statusText = '') {
  // The optional leading colon marks the reason phrase, never an HTTP
  // field. A field name cannot be empty. Keep byte strings intact.
  if (typeof statusText !== 'string' || /[^\t\x20-\x7e\x80-\xff]/.test(statusText)) {
    throw new TypeError('Invalid transport status text');
  }
  const lines = statusText ? [':' + statusText] : [];
  for (const [name, value] of headers) {
    if (typeof name !== 'string' || !name || typeof value !== 'string' ||
        /[:\r\n]/.test(name) || /[\r\n]/.test(value) || /[^\x00-\xff]/.test(name + value)) {
      throw new TypeError('Invalid transport header');
    }
    lines.push(name + ':' + value);
  }
  return Uint8Array.from(lines.join('\n'), c => c.charCodeAt(0));
}

// Pointer Events § Coalesced events. The parent move already carries the
// latest sample. Historical events may have no target for offsetX/Y, so
// locate them relative to the dispatched event in the same CSS coordinates.
function touchHistory(event, x, y) {
  const samples = event.getCoalescedEvents?.();
  if (!samples?.length) return;
  let data, n = 0, last = -Infinity;
  for (const sample of samples) {
    if (sample.pointerId !== event.pointerId ||
        !(last < sample.timeStamp && sample.timeStamp < event.timeStamp)) continue;
    last = sample.timeStamp;
    data ??= new Float64Array(samples.length * 6);
    data[n++] = x + (sample.clientX - event.clientX);
    data[n++] = y + (sample.clientY - event.clientY);
    data[n++] = sample.width / 2;
    data[n++] = sample.height / 2;
    data[n++] = sample.pressure;
    data[n++] = (timeOrigin + sample.timeStamp) / 1000;
  }
  if (n) return new Uint8Array(data.buffer, 0, n * Float64Array.BYTES_PER_ELEMENT);
}

// OfflineAudioContext is a Window API. Each decodeAudioData call already
// owns a separate WASI worker, so only that thread waits for its result.
function decodeAudioFile(port) {
  let buffer;
  port.onmessage = async ({ data: request }) => {
    const { op, rate, state, samples, index } = request;
    if (op === 'discard') {
      buffer = undefined;
      port.close();
      return;
    }
    let ok = false;
    try {
      if (op === 'decode') {
        const context = new OfflineAudioContext(1, 1, rate);
        buffer = await context.decodeAudioData(request.bytes.slice().buffer);
        request.info.set([buffer.length, buffer.numberOfChannels]);
      } else {
        samples.set(buffer.getChannelData(index));
      }
      ok = true;
    } catch {
      buffer = undefined;
    } finally {
      Atomics.store(state, 0, ok ? 1 : -1);
      Atomics.notify(state, 0, 1);
    }
  };
}

export async function createBrowser({ canvas, url = 'about:home', transport = localFetch, textInput = createTextInput, fonts = true,
  initialHeapMiB = 672, discardableMemoryMiB, mainThreadPolicy, userAgent, webSocketTransport,
  wasm = new URL('./rechrom.wasm', import.meta.url), onFirstFrame, onTitle, onBrowserMessage, onMemoryUsage, onError = console.error }) {
  if (!crossOriginIsolated) throw new Error('Rechrom needs cross-origin isolation (COOP and COEP)');
  if (onBrowserMessage !== undefined && typeof onBrowserMessage !== 'function')
    throw new TypeError('Expected onBrowserMessage(message, browser)');
  if (webSocketTransport !== undefined && typeof webSocketTransport?.connect !== 'function')
    throw new TypeError('Expected webSocketTransport.connect(request, events)');
  if (typeof transport?.start !== 'function') throw new TypeError('Expected transport.start(request)');
  if (userAgent !== undefined && (typeof userAgent !== 'string' || !userAgent ||
      userAgent.trim() !== userAgent || /[^\x20-\x7e]/.test(userAgent)))
    throw new TypeError('userAgent must be non-empty printable ASCII without surrounding whitespace');
  if (mainThreadPolicy !== undefined && mainThreadPolicy !== 'shared' && mainThreadPolicy !== 'dedicated' &&
      !(Number.isInteger(mainThreadPolicy) && mainThreadPolicy > 0 && mainThreadPolicy <= 0xffffffff))
    throw new TypeError("mainThreadPolicy must be 'shared', 'dedicated' or a positive thread count");
  const context = canvas.getContext('2d', { alpha: false });
  if (!context) throw new Error('Canvas 2D context unavailable');
  const response = await fetch(wasm);
  if (!response.ok) throw new Error(`Rechrom WASM download failed (${response.status})`);
  let module = await WebAssembly.compileStreaming(response);
  if (mainThreadPolicy !== undefined && mainThreadPolicy !== 'dedicated' &&
      WebAssembly.Module.imports(module).some(i => i.module === 'scriptruntime'))
    throw new TypeError("The host script backend requires mainThreadPolicy 'dedicated'");
  // WASI sbrk starts above the imported memory. Keep room here for the
  // reactor's static data and stack, then reserve heap via the allocator.
  const initial = 1024, maximum = 16384;
  if (!Number.isInteger(initialHeapMiB) || initialHeapMiB < 0 || initialHeapMiB * 16 > maximum - initial)
    throw new RangeError('initialHeapMiB must fit in the shared WebAssembly memory');
  if (discardableMemoryMiB !== undefined &&
      (!Number.isInteger(discardableMemoryMiB) || discardableMemoryMiB < 0 || discardableMemoryMiB * 16 > maximum))
    throw new RangeError('discardableMemoryMiB must fit in the shared WebAssembly memory');
  let memory = new WebAssembly.Memory({ initial, maximum, shared: true });
  const counters = new Int32Array(new SharedArrayBuffer(12));
  counters[0] = 2; // WASI thread ids start after the main thread.
  // Only the UI reactor and WASI threads report completion. Keep codecs
  // available until the last synchronous caller has returned.
  const workers = new Set(), codecs = new Map(), requests = new Map();
  const lifetime = new AbortController();
  const { signal } = lifetime;
  const ready = Promise.withResolvers();
  const closed = Promise.withResolvers();
  let shutdownTimer;
  let pendingStats;
  function memoryStats() {
    if (signal.aborted) return Promise.reject(signal.reason);
    if (!pendingStats) {
      pendingStats = Promise.withResolvers();
      post('memoryStats');
    }
    return pendingStats.promise;
  }
  let ui, inspectionModule, raf, interval = 1 / 60, previous;
  const intervals = [];
  function frame(t) {
    // Keep the display clock running independently of BeginFrame demand.
    // A wheel delivered just before rAF must not wait for a worker round trip.
    raf = requestAnimationFrame(frame);
    const delta = (t - previous) / 1000;
    previous = t;
    // Ignore isolated misses but follow sustained refresh rate changes.
    if (delta > 0 && delta < 0.04) {
      if (intervals.length === 5) intervals.shift();
      intervals.push(delta);
      const sorted = intervals.slice().sort((a, b) => a - b);
      interval = sorted[(sorted.length - 1) >> 1];
    }
    // Keep at most one pulse queued while the UI worker is busy.
    if (!Atomics.exchange(counters, 2, 1))
      ui.postMessage({ type: 'frame', timestamp: (timeOrigin + t) / 1000, interval });
  }
  const post = (type, args = [], strings = []) => {
    if (!signal.aborted) ui.postMessage({ type, args, strings });
  };
  function sendBrowserMessage({ type, payload = '' }) {
    signal.throwIfAborted();
    if (typeof type !== 'string' || typeof payload !== 'string')
      throw new TypeError('Expected a string type and payload');
    ui.postMessage({ type: 'browserMessage', message: { type, payload } });
  }
  let editor, sequence = 0;
  function edit(kind, text = '', start = 0, end = start, formats) {
    if (editor === undefined || signal.aborted) return;
    sequence = (sequence + 1) >>> 0 || 1;
    ui.postMessage({ type: 'ime', args: [editor, sequence, kind, start, end], text, formats });
  }
  function key(down, keyCode, key, code, location = 0, modifiers = 0, repeat = false) {
    post('key', [down, keyCode, location, modifiers, repeat], [key, code]);
  }
  const client = textInput?.({ canvas, signal,
    commit: text => edit(0, text),
    compose: (text, start = text.length, end = start, formats) => edit(1, text, start, end, formats),
    finish: () => edit(2),
    select: (start, end) => edit(3, '', start, end),
    replace: (start, end, text) => edit(4, text, start, end),
    enter() { for (const down of [true, false]) key(down, 13, 'Enter', 'Enter'); },
  });
  // Changing the backing dimensions clears an opaque canvas to black.
  // Keep displaying the last frame until its replacement arrives.
  let width = canvas.width, height = canvas.height;
  function resize() {
    const scale = window.devicePixelRatio || 1;
    const w = Math.round(canvas.clientWidth * scale), h = Math.round(canvas.clientHeight * scale);
    if (w === 0 || h === 0) return;
    if (width !== w || height !== h) {
      width = w;
      height = h;
      if (ui) post('resize', [w, h, scale]);
    }
  }
  const observer = new ResizeObserver(resize);
  function finishShutdown(clean) {
    clearTimeout(shutdownTimer);
    for (const worker of workers) worker.terminate();
    workers.clear();
    for (const worker of codecs.values()) worker.terminate();
    codecs.clear();
    // A retained, disposed SDK handle must not pin the shared memory.
    ui = memory = module = inspectionModule = image = words = undefined;
    closed.resolve(clean);
  }
  function dispose() {
    shutdown(true);
    return closed.promise;
  }
  function shutdown(graceful) {
    if (signal.aborted) return;
    lifetime.abort();
    pendingStats?.reject(signal.reason);
    pendingStats = undefined;
    observer.disconnect();
    cancelAnimationFrame(raf);
    ready.reject(new Error('Rechrom closed during startup'));
    if (graceful && ui) {
      // A trap or an unresponsive host import may prevent completion.
      // Normally the last 'finished' message cancels this fallback.
      shutdownTimer = setTimeout(() => finishShutdown(false), 30000);
      try {
        ui.postMessage({ type: 'shutdown' });
      } catch {
        finishShutdown(false);
      }
    } else {
      finishShutdown(false);
    }
    for (const request of requests.values()) request.controller.abort();
    requests.clear();
    for (const id of sockets.keys()) releaseSocket(id);
    transport.close?.();
  }
  function fail(error) {
    if (signal.aborted) {
      finishShutdown(false);
      return;
    }
    ready.reject(error);
    shutdown(false);
    onError(error);
  }
  const encoder = new TextEncoder();
  // Only the embedder may open a connection. Never feed a guest URL directly
  // to the outer browser's WebSocket, which would use its ambient cookies.
  const sockets = new Map();
  const socketText = new TextDecoder('utf-8', { ignoreBOM: true });
  function releaseSocket(id) {
    const entry = sockets.get(id);
    sockets.delete(id);
    entry?.channel?.dispose();
  }
  function startSocket({ id, url, origin, protocols }) {
    const entry = {};
    sockets.set(id, entry);
    function emit(kind, code = 0, value = '') {
      if (!sockets.has(id) || signal.aborted) return;
      const data = typeof value === 'string' ? encoder.encode(value) : new Uint8Array(value).slice();
      ui.postMessage({ type: 'socketEvent', id, kind, code, data }, [data.buffer]);
      if (kind === 0 || kind >= 5) releaseSocket(id);
    }
    entry.fail = () => emit(0);
    try {
      entry.channel = webSocketTransport.connect({ url, origin, protocols }, {
        open: (protocol = '', extensions = '') => emit(1, 0, protocol + '\n' + extensions),
        message: data => emit(typeof data === 'string' ? 2 : 3, 0, data),
        consumed: bytes => emit(4, bytes),
        close: (clean, code, reason) => emit(clean ? 5 : 6, code, reason),
        error: entry.fail,
      });
      if (!sockets.has(id)) entry.channel.dispose();
    } catch { entry.fail(); }
  }
  function sendSocket({ id, kind, code, data }) {
    const entry = sockets.get(id);
    if (!entry) return;
    try {
      if (kind === 5) entry.channel.close(code, socketText.decode(data));
      else entry.channel.send(kind === 2 ? socketText.decode(data) : data);
    } catch { entry.fail(); }
  }
  function reply(id, kind, data) {
    if (!requests.has(id)) return;
    if (kind === 0 || kind === 2 || kind === 3) requests.delete(id);
    ui.postMessage({ type: 'resource', id, kind, data }, [data.buffer]);
  }
  async function load({ id, method, url, headers, body }) {
    const request = { controller: new AbortController() };
    requests.set(id, request);
    try {
      const res = await transport.start({
        method, url, headers: fields(headers), body, signal: request.controller.signal,
      });
      if (request.controller.signal.aborted) {
        await res.body?.cancel();
        return;
      }
      if (!Number.isInteger(res.status) || res.status < 100 || res.status > 599) {
        throw new TypeError('Invalid transport status');
      }
      const head = encodeHeaders(res.headers, res.statusText);
      // Do not read the body until the loader asks for bytes.
      request.reader = res.body?.getReader({ mode: 'byob' });
      // A closed byte stream has drained its queue. Only a successful close
      // signals EOF. The next read still reports a rejected stream's error.
      request.reader?.closed.then(() => { request.closed = true; }, () => {});
      reply(id, res.status, head);
    } catch (error) {
      request.controller.abort();
      reply(id, 0, encoder.encode(String(error)));
    }
  }
  async function read({ id, max }) {
    const request = requests.get(id);
    if (!request) return;
    try {
      const result = request.closed ? null : await request.reader?.read(new Uint8Array(max));
      if (!result || result.done) reply(id, 2, new Uint8Array());
      // A final nonempty view can arrive together with the close signal.
      // Forward both so the consumer need not allocate a fresh view for EOF.
      else reply(id, request.closed ? 3 : 1, result.value);
    } catch (error) {
      request.controller.abort();
      reply(id, 0, encoder.encode(String(error)));
    }
  }
  // ImageData requires unshared storage. Reuse one strip of physical rows
  // for all damage, keeping the shared frame leased until the last write.
  const maxStripRows = 512;
  let image, words;
  canvas.addEventListener('contextrestored', () => post('redraw'), { signal });
  function present({ ptr, damage }) {
    if (context.isContextLost?.()) return false;
    if (canvas.width !== width) canvas.width = width;
    if (canvas.height !== height) canvas.height = height;
    const rows = Math.min(height, maxStripRows);
    if (!image || image.width !== width || image.height !== rows) {
      image = context.createImageData(width, rows);
      words = new Uint32Array(image.data.buffer);
    }
    const src = new Uint32Array(memory.buffer, ptr, width * height);
    for (let i = 0; i < damage.length; i += 4) {
      const x = damage[i], y = damage[i + 1], w = damage[i + 2], h = damage[i + 3];
      for (let top = y; top < y + h; top += rows) {
        const count = Math.min(rows, y + h - top);
        const start = top * width + x;
        if (w === width) {
          words.set(src.subarray(start, start + w * count));
        } else if (w <= 32) {
          // Scrollbars and small animations often damage just a few columns.
          // Copy up to 128 bytes inline to avoid a temporary view per row.
          for (let row = 0, offset = start, dest = x; row < count;
               row++, offset += width, dest += width) {
            for (let col = 0; col < w; col++) words[dest + col] = src[offset + col];
          }
        } else {
          for (let row = 0, offset = start; row < count; row++, offset += width)
            words.set(src.subarray(offset, offset + w), row * width + x);
        }
        context.putImageData(image, 0, top, x, 0, w, count);
      }
    }
    return !context.isContextLost?.();
  }
  // Connect each decoder once. Subsequent requests and shared pixel views
  // travel directly between Workers, never through the presentation loop.
  function connectCodec(type, port) {
    try {
      let worker = codecs.get(type);
      if (!worker) {
        const url = type === 'images' ? new URL('./images.js', import.meta.url)
          : type === 'audio' ? new URL('./audio.js', import.meta.url) : new URL('./video.js', import.meta.url);
        worker = new Worker(url, { type: 'module' });
        codecs.set(type, worker);
        worker.onerror = event => fail(new Error(event.message || type + ' Worker failed'));
      }
      worker.postMessage(port, [port]);
    } catch (error) {
      fail(error);
    }
  }
  // One mixer per browser, one schedule per engine output thread. Keep a
  // short lead for message jitter and never replay a background tab's backlog.
  let audioContext;
  function resumeAudio() {
    if (audioContext && audioContext.state !== 'running') audioContext.resume().catch(() => {});
  }
  for (const event of ['pointerup', 'keydown']) canvas.addEventListener(event, resumeAudio, { signal });
  signal.addEventListener('abort', () => audioContext?.close().catch(() => {}));
  function playAudio({ samples, rate, time }, next) {
    if (timeOrigin + performance.now() - time > 150) return 0;
    try {
      const ctx = audioContext ??= new AudioContext();
      if (ctx.state !== 'running') return 0;
      if (next > ctx.currentTime + 0.15) return next;
      const buffer = ctx.createBuffer(2, samples.length / 2, rate);
      for (let i = 0; i < 2; i++) {
        const plane = buffer.getChannelData(i);
        for (let j = 0; j < plane.length; j++) plane[j] = samples[2 * j + i];
      }
      const source = ctx.createBufferSource();
      source.buffer = buffer;
      source.connect(ctx.destination);
      const when = next > ctx.currentTime ? next : ctx.currentTime + 0.04;
      source.start(when);
      return when + buffer.duration;
    } catch {
      // The output device is optional. Keep the media clock running.
      return 0;
    }
  }
  function startWorker(options) {
    let nextAudioTime = 0;
    // Rust writes the panic header to stderr before trapping. fd_write
    // can split a line. Only expose the thread name and source location.
    let fragment = '', diagnostic;
    function recordStderr(text) {
      const lines = fragment + text;
      fragment = lines.slice(lines.lastIndexOf('\n') + 1).slice(-512);
      const panic = lines.match(/^thread '([^'\n]*)'(?: \(\d+\))? panicked at (?:.*[/\\])?([\w.-]+\.rs:\d+:\d+):/m);
      if (panic) {
        const name = /^[\w.-]{1,64}$/.test(panic[1]) ? panic[1] + ' ' : '';
        diagnostic = name + 'panic at ' + panic[2];
      }
      const allocation = lines.match(/^memory allocation of \d+ bytes failed/m);
      if (allocation) diagnostic = allocation[0];
    }
    function workerFailed(phase, message, stack) {
      if (signal.aborted) {
        finishShutdown(false);
        return;
      }
      const size = Math.ceil(memory.buffer.byteLength / 1048576);
      const details = ['Worker ' + (options.tid ?? 'UI'), phase, 'WASM ' + size + ' MiB', 'workers=' + workers.size];
      if (diagnostic) details.push(diagnostic);
      // Safari's exception text often shows only the WASI entry point.
      // Preserve the innermost Wasm frames for hosts showing just message.
      const frames = Array.from(stack?.matchAll(/wasm-function\[(\d+)\]/g) ?? [], m => m[1]).slice(0, 12);
      if (frames.length) details.push('wasm=' + frames.join('/'));
      const error = new Error(message + ' [' + details.join(', ') + ']');
      if (stack) error.stack = error.message + '\n' + stack;
      fail(error);
    }
    let worker;
    try {
      worker = new Worker(new URL('./worker.js', import.meta.url), { type: 'module' });
    } catch (error) {
      workerFailed('create', String(error), error.stack);
      return;
    }
    workers.add(worker);
    worker.onerror = event => workerFailed('uncaught', event.message || 'Worker failed', event.error?.stack);
    worker.onmessage = ({ data: m }) => {
      if (!workers.has(worker)) return;
      // A spawn was already accepted by WASI before its caller posted
      // 'finished'. Preserve ordering and service blocking codec calls
      // even after the embedder has stopped accepting UI events.
      switch (m.type) {
        case 'spawn': startWorker({ tid: m.tid, arg: m.arg }); return;
        case 'finished':
          workers.delete(worker);
          if (signal.aborted && !workers.size) finishShutdown(true);
          return;
        case 'audioFile': decodeAudioFile(m.port); return;
        case 'fontLineHeight': fontLineHeight(canvas, m); return;
        case 'alternateSpacing':
        case 'usedFontHeights': measureFontGlyphs(canvas, m); return;
        case 'images': case 'video': case 'audio': connectCodec(m.type, m.port); return;
        case 'error': workerFailed(m.phase, m.message, m.stack); return;
      }
      if (signal.aborted) return;
      switch (m.type) {
        case 'memoryStats': {
          if (!pendingStats) break;
          // The UI reactor and codec Workers have no WASI-spawned stack.
          const stats = memorySnapshot(m, maximum * 65536, workers.size - 1);
          if (stats.status === 'inconsistent' && !pendingStats.retried) {
            pendingStats.retried = true;
            post('memoryStats');
            break;
          }
          pendingStats.resolve(stats);
          pendingStats = undefined;
          break;
        }
        case 'inspectionError': onError(new Error('DevTools session: ' + m.message)); break;
        case 'browserMessage':
          if (worker === ui && onBrowserMessage) {
            Promise.resolve().then(() => {
              if (!signal.aborted) return onBrowserMessage(m.message, browser);
            }).catch(error => { if (!signal.aborted) onError(error); });
          }
          break;
        case 'audioOutput': nextAudioTime = playAudio(m, nextAudioTime); break;
        case 'wake': post('wake'); break;
        case 'present': {
          if (m.width !== width || m.height !== height) {
            post('presented', [m.id, false]);
            break;
          }
          let shown;
          try {
            shown = present(m);
          } catch (error) {
            post('presented', [m.id, false]);
            fail(error);
            break;
          }
          post('presented', [m.id, shown]);
          if (shown && onFirstFrame) {
            onFirstFrame();
            onFirstFrame = undefined;
          }
          break;
        }
        case 'socketStart': startSocket(m); break;
        case 'socketSend': sendSocket(m); break;
        case 'socketRelease': releaseSocket(m.id); break;
        case 'fetch': load(m); break;
        case 'read': read(m); break;
        case 'cancel': requests.get(m.id)?.controller.abort(); requests.delete(m.id); break;
        case 'title': onTitle?.(m.value); break;
        case 'touchEditor':
          client?.prepareTouch?.(m.request, m.target);
          break;
        case 'text':
          if (editor !== m.editor) {
            editor = m.editor;
            sequence = 0;
          }
          // A Page echo must not overwrite a more recent local IME edit.
          if (!sequence || (m.state?.sequence >>> 0) === sequence)
            client?.updateState(m.state);
          // A widget request is independent of the editor's text revision.
          if (m.showImeIfNeeded) client?.activate?.();
          break;
        case 'cursor':
          canvas.style.cursor = m.value.includes('kColumnResize') ? 'col-resize' :
            m.value.includes('kRowResize') ? 'row-resize' :
            m.value.includes('kHand') ? 'pointer' : m.value.includes('kIBeam') ? 'text' : 'auto';
          break;
        case 'log':
          if (m.fd === 2) recordStderr(m.text);
          (m.fd === 1 ? console.log : console.error)(m.text);
          break;
        case 'ready': ready.resolve(); break;
        case 'close': dispose(); break;
      }
    };
    try {
      worker.postMessage({ type: 'boot', module, inspectionModule, memory, counters,
        fonts: !!fonts, fontLineHeight: !!fonts && CSS.supports('height', '1lh'), ...options });
    } catch (error) {
      workerFailed('boot', String(error), error.stack);
    }
    return worker;
  }
  resize();
  // A time zone is a platform fact, independent of the guest's Intl API.
  // The host itself may be an engine built without ECMA-402.
  const host = globalThis.Intl;
  const zone = host?.DateTimeFormat?.().resolvedOptions().timeZone || 'UTC';
  const canFormat = host?.DateTimeFormat && host.Collator && host.RelativeTimeFormat &&
    host.Locale?.prototype.maximize && host.Locale.prototype.minimize &&
    host.ListFormat && host.NumberFormat && host.PluralRules;
  // ui/base/pointer/pointer_device.h bit masks. Hybrid devices can have
  // both coarse and fine pointers, independent of the primary pointer.
  const matches = query => matchMedia('(' + query + ')').matches;
  const pointerTypes = prefix => ((matches(prefix + 'pointer: coarse') ? 2 : 0) |
    (matches(prefix + 'pointer: fine') ? 4 : 0)) || 1;
  const hover = prefix => matches(prefix + 'hover: hover') ? 2 : 1;
  const pointers = [pointerTypes('any-'), hover('any-'), pointerTypes(''), hover(''), navigator.maxTouchPoints];
  const settings = [url, location.origin, navigator.language, zone, navigator.platform,
    canFormat ? '1' : '0', (transport === localFetch ? 'fetch' : 'http') + (webSocketTransport ? '+ws' : '')];
  settings.push(mainThreadPolicy ?? '', userAgent ?? '', discardableMemoryMiB ?? 'auto');
  ui = startWorker({ pointers, maximum, initialHeapBytes: initialHeapMiB * 1048576,
    size: [width, height, devicePixelRatio], settings });
  if (signal.aborted) return ready.promise;
  const browser = { dispose, memoryStats, sendBrowserMessage, navigate(address) { post('navigate', [], [address]); } };
  if (typeof bindDevToolsHost === 'function') {
    const defaultHandler = bindDevToolsHost(browser, ui, signal, module => { inspectionModule = module; });
    onBrowserMessage ??= defaultHandler;
  }
  if (typeof bindMemoryHost === 'function') {
    onBrowserMessage = bindMemoryHost(browser, post, signal, onBrowserMessage, {
      initialBytes: initial * 65536, limitBytes: maximum * 65536, onMemoryUsage,
    });
  }
  observer.observe(canvas);
  window.addEventListener('resize', resize, { signal });
  const on = (type, fn) => canvas.addEventListener(type, fn, { signal, passive: false });
  const flags = e => e.shiftKey | e.ctrlKey << 1 | e.altKey << 2 | e.metaKey << 3;
  canvas.tabIndex = 0;
  // The canvas and its native editor form one focused Rechrom window.
  const surfaces = new Set([canvas, ...(client?.elements ?? [])]);
  for (const element of surfaces) {
    for (const type of ['focus', 'blur']) element.addEventListener(type, e => {
      if (!surfaces.has(e.relatedTarget)) post('focus', [type === 'focus']);
    }, { signal });
    for (const type of ['keydown', 'keyup']) element.addEventListener(type, e => {
      if (e.isComposing || e.keyCode === 229 || e.key === 'Process' ||
          e.key === 'Dead' || e.key === 'Unidentified') return;
      if (element !== canvas && (e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'v') return;
      e.preventDefault();
      key(type === 'keydown', e.keyCode, e.key, e.code, e.location, flags(e), e.repeat);
    }, { signal });
  }
  // Let Rechrom arbitrate scrolling and pinch on the canvas. Listen only
  // to Pointer Events so a host compatibility mouse event can't tap twice.
  const previousTouchAction = canvas.style.touchAction;
  canvas.style.touchAction = 'none';
  signal.addEventListener('abort', () => { canvas.style.touchAction = previousTouchAction; }, { once: true });
  const pointerEvents = ['pointermove', 'pointerdown', 'pointerup', 'pointerenter', 'pointerleave',
    'pointercancel', 'lostpointercapture'];
  for (const [kind, name] of pointerEvents.entries()) {
    on(name, e => {
      const touch = e.pointerType === 'touch';
      if (touch ? kind === 3 || kind === 4 : !e.isPrimary || kind >= 5) return;
      const delivery = touch && (timeOrigin + performance.now()) / 1000;
      if (kind === 1) {
        if (e.isPrimary) {
          const focused = canvas.ownerDocument.activeElement;
          if (surfaces.has(focused) && focused !== canvas) e.preventDefault();
          else canvas.focus({ preventScroll: true });
        }
        canvas.setPointerCapture(e.pointerId);
      }
      if (touch) {
        const x = e.offsetX, y = e.offsetY;
        const args = [kind, e.pointerId, x, y, e.width / 2, e.height / 2, e.pressure,
          flags(e), (timeOrigin + e.timeStamp) / 1000, delivery, 1 / interval];
        const data = kind === 0 ? touchHistory(e, x, y) : undefined;
        if (data) ui.postMessage({ type: 'touch', args, data }, [data.buffer]);
        else {
          const request = kind === 1 && e.isTrusted && e.isPrimary ? client?.beginTouch?.() : 0;
          ui.postMessage({ type: 'touch', args, request });
        }
      } else {
        post('mouse', [kind, e.offsetX, e.offsetY, e.button, e.buttons, e.detail || 1, flags(e),
          e.screenX, e.screenY, (timeOrigin + e.timeStamp) / 1000]);
      }
    });
  }
  on('wheel', e => {
    e.preventDefault();
    const unit = e.deltaMode === 2 ? canvas.clientHeight : 1;
    post('wheel', [e.offsetX, e.offsetY, e.deltaX * unit, e.deltaY * unit, e.deltaMode !== 1,
      flags(e), (timeOrigin + e.timeStamp) / 1000, e.momentum === true]);
  });
  await ready.promise;
  if (!signal.aborted) raf = requestAnimationFrame(frame);
  return browser;
}
