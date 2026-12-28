import { wasiImports } from './wasi.js';

let api, memory, counters, timer;
const decoder = new TextDecoder();
const encoder = new TextEncoder();
const read = (ptr, size) => decoder.decode(new Uint8Array(memory.buffer, ptr, size).slice());
const send = (message, transfer = []) => postMessage(message, transfer);
function input(data) {
  const ptr = api.input(data.byteLength);
  new Uint8Array(memory.buffer, ptr, data.byteLength).set(data);
}

const rechrom = {
  wake() {
    if (!Atomics.exchange(counters, 1, 1)) send({ type: 'wake' });
  },
  request_frame() {
    if (!Atomics.exchange(counters, 2, 1)) send({ type: 'frame' });
  },
  deadline(delay) {
    clearTimeout(timer);
    if (delay >= 0) timer = setTimeout(() => api.timer(), Math.min(2147483647, delay));
  },
  title(ptr, length) { send({ type: 'title', value: read(ptr, length) }); },
  cursor(ptr, length) { send({ type: 'cursor', value: read(ptr, length) }); },
  close_window() { send({ type: 'close' }); },
  text_input(active) { send({ type: 'text', active }); },
  present(ptr, width, height) {
    // Snapshot the renderer's lease before returning it to the worker pool.
    const pixels = new Uint8ClampedArray(memory.buffer, ptr, width * height * 4).slice();
    send({ type: 'present', width, height, pixels }, [pixels.buffer]);
  },
  fetch_start(id, ptr, len, headers, count) {
    send({ type: 'fetch', id, url: read(ptr, len), headers: read(headers, count) });
  },
  fetch_read(id, max) { send({ type: 'read', id, max }); },
  fetch_cancel(id) { send({ type: 'cancel', id }); },
};

// Keep startup messages in delivery order while the optional bridge loads.
// The no-Intl and bundled builds never fetch intl.js.
let loading;
self.onmessage = async ({ data: msg }) => {
  try {
    if (loading) await loading;
    switch (msg.type) {
      case 'boot': {
        ({ memory, counters } = msg);
        const imports = wasiImports(memory, counters, send);
        if (WebAssembly.Module.imports(msg.module).some(i => i.module === 'intl')) {
          loading = import('./intl.js');
          const { intlImports } = await loading;
          loading = undefined;
          imports.intl = intlImports(memory);
        }
        api = new WebAssembly.Instance(msg.module, { ...imports, rechrom }).exports;
        if (msg.tid) {
          api.wasi_thread_start(msg.tid, msg.arg);
          send({ type: 'finished' });
          self.close();
          return;
        }
        api._initialize();
        input(encoder.encode(msg.settings.join('\0')));
        if (!api.start(...msg.size, navigator.hardwareConcurrency || 0)) {
          throw new Error('Rechrom startup failed');
        }
        send({ type: 'ready' });
        break;
      }
      case 'wake':
        Atomics.store(counters, 1, 0);
        api.pump();
        break;
      case 'frame':
        Atomics.store(counters, 2, 0);
        api.frame(msg.timestamp, (performance.timeOrigin + performance.now()) / 1000, msg.interval);
        break;
      case 'resource':
        input(msg.data);
        api.resource(msg.id, msg.kind);
        break;
      case 'key': case 'navigate':
        input(encoder.encode(msg.strings.join('\0')));
        api[msg.type](...msg.args);
        break;
      case 'mouse': case 'wheel': case 'focus': case 'resize':
        api[msg.type](...msg.args);
        break;
    }
  } catch (error) {
    send({ type: 'error', message: String(error.stack || error) });
  }
};
