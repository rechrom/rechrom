// Browser-facing ES module. The page only hosts the canvas, workers and Fetch.
export async function createBrowser({ canvas, url = 'about:home',
  wasm = new URL('./rechrom.wasm', import.meta.url), onTitle, onError = console.error }) {
  if (!crossOriginIsolated) throw new Error('Rechrom needs cross-origin isolation (COOP and COEP)');
  const context = canvas.getContext('2d', { alpha: false });
  if (!context) throw new Error('Canvas 2D context unavailable');
  const response = await fetch(wasm);
  if (!response.ok) throw new Error(`Rechrom WASM download failed (${response.status})`);
  const module = await WebAssembly.compileStreaming(response);
  const memory = new WebAssembly.Memory({ initial: 2048, maximum: 16384, shared: true });
  const counters = new Int32Array(new SharedArrayBuffer(12));
  counters[0] = 2; // WASI thread ids start after the main thread.
  const workers = new Set(), requests = new Map();
  const lifetime = new AbortController();
  const { signal } = lifetime;
  const ready = Promise.withResolvers();
  let ui, raf, interval = 1 / 60, previous;
  const post = (type, args = [], strings = []) => ui.postMessage({ type, args, strings });
  function resize() {
    const scale = window.devicePixelRatio || 1;
    const w = Math.round(canvas.clientWidth * scale), h = Math.round(canvas.clientHeight * scale);
    if (w === 0 || h === 0) return;
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
      if (ui) post('resize', [w, h, scale]);
    }
  }
  const observer = new ResizeObserver(resize);
  function dispose() {
    if (signal.aborted) return;
    lifetime.abort();
    observer.disconnect();
    cancelAnimationFrame(raf);
    for (const worker of workers) worker.terminate();
    workers.clear();
    for (const request of requests.values()) request.controller.abort();
    requests.clear();
    ready.reject(new Error('Rechrom closed during startup'));
  }
  function fail(error) {
    ready.reject(error);
    dispose();
    onError(error);
  }
  const encoder = new TextEncoder();
  function reply(id, kind, data) {
    if (!requests.has(id)) return;
    if (kind === 0 || kind === 2) requests.delete(id);
    ui.postMessage({ type: 'resource', id, kind, data }, [data.buffer]);
  }
  async function load({ id, url, headers }) {
    const request = { controller: new AbortController() };
    requests.set(id, request);
    try {
      const fields = new Headers();
      for (const line of headers.split('\n')) {
        const i = line.indexOf(':');
        if (i > 0) fields.append(line.slice(0, i), line.slice(i + 1));
      }
      const res = await fetch(url, { headers: fields, signal: request.controller.signal,
        mode: 'same-origin', credentials: 'omit', redirect: 'error', referrerPolicy: 'no-referrer' });
      // A BYOB reader limits every transfer to the consumer's requested size.
      // Do not read even the first byte until the loader asks for it.
      request.reader = res.body?.getReader({ mode: 'byob' });
      const head = Array.from(res.headers, ([k, v]) => k + ':' + v);
      reply(id, res.status, encoder.encode(head.join('\n')));
    } catch (error) {
      request.controller.abort();
      reply(id, 0, encoder.encode(String(error)));
    }
  }
  async function read({ id, max }) {
    const request = requests.get(id);
    if (!request) return;
    try {
      const result = await request.reader?.read(new Uint8Array(max));
      if (!result || result.done) reply(id, 2, new Uint8Array());
      else reply(id, 1, result.value);
    } catch (error) {
      request.controller.abort();
      reply(id, 0, encoder.encode(String(error)));
    }
  }
  function startWorker(options) {
    const worker = new Worker(new URL('./worker.js', import.meta.url), { type: 'module' });
    workers.add(worker);
    worker.onerror = event => fail(new Error(event.message || 'Worker failed'));
    worker.onmessage = ({ data: m }) => {
      if (signal.aborted) return;
      switch (m.type) {
        case 'spawn': startWorker({ tid: m.tid, arg: m.arg }); break;
        case 'finished': workers.delete(worker); break;
        case 'wake': post('wake'); break;
        case 'frame':
          raf = requestAnimationFrame(t => {
            const delta = (t - previous) / 1000;
            if (delta > 0 && delta < 0.04) interval = delta;
            previous = t;
            ui.postMessage({ type: 'frame', timestamp: (performance.timeOrigin + t) / 1000, interval });
          });
          break;
        case 'present':
          if (m.width === canvas.width && m.height === canvas.height)
            context.putImageData(new ImageData(m.pixels, m.width, m.height), 0, 0);
          break;
        case 'fetch': load(m); break;
        case 'read': read(m); break;
        case 'cancel': requests.get(m.id)?.controller.abort(); requests.delete(m.id); break;
        case 'title': onTitle?.(m.value); break;
        case 'text': canvas.inputMode = m.active ? 'text' : 'none'; break;
        case 'cursor':
          canvas.style.cursor = m.value.includes('kHand') ? 'pointer' : m.value.includes('kIBeam') ? 'text' : 'auto';
          break;
        case 'error': fail(new Error(m.message)); break;
        case 'log': (m.fd === 1 ? console.log : console.error)(m.text); break;
        case 'ready': ready.resolve(); break;
        case 'close': dispose(); break;
      }
    };
    worker.postMessage({ type: 'boot', module, memory, counters, ...options });
    return worker;
  }
  resize();
  // A time zone is a platform fact, independent of the guest's Intl API.
  // The host itself may be an engine built without ECMA-402.
  const host = globalThis.Intl;
  const zone = host?.DateTimeFormat?.().resolvedOptions().timeZone || 'UTC';
  const canFormat = host?.DateTimeFormat && host.Collator && host.RelativeTimeFormat;
  ui = startWorker({ size: [canvas.width, canvas.height, devicePixelRatio],
    settings: [url, location.origin, navigator.language, zone, navigator.platform, canFormat ? '1' : '0'] });
  observer.observe(canvas);
  window.addEventListener('resize', resize, { signal });
  const on = (type, fn) => canvas.addEventListener(type, fn, { signal, passive: false });
  const flags = e => e.shiftKey | e.ctrlKey << 1 | e.altKey << 2 | e.metaKey << 3;
  canvas.tabIndex = 0;
  on('focus', () => post('focus', [true]));
  on('blur', () => post('focus', [false]));
  for (const [kind, name] of ['pointermove', 'pointerdown', 'pointerup', 'pointerenter', 'pointerleave'].entries()) {
    on(name, e => {
      if (!e.isPrimary) return;
      if (kind === 1) { canvas.focus({ preventScroll: true }); canvas.setPointerCapture(e.pointerId); }
      post('mouse', [kind, e.offsetX, e.offsetY, e.button, e.buttons, e.detail || 1, flags(e)]);
    });
  }
  on('wheel', e => {
    e.preventDefault();
    const unit = e.deltaMode === 2 ? canvas.clientHeight : 1;
    post('wheel', [e.offsetX, e.offsetY, e.deltaX * unit, e.deltaY * unit, e.deltaMode !== 1, flags(e)]);
  });
  for (const type of ['keydown', 'keyup']) on(type, e => {
    if (e.isComposing) return;
    e.preventDefault();
    post('key', [type === 'keydown', e.keyCode, e.location, flags(e), e.repeat], [e.key, e.code]);
  });
  await ready.promise;
  return { dispose, navigate(address) { post('navigate', [], [address]); } };
}
