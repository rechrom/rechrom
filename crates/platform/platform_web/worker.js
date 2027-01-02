import { textCodecImports } from './text_codec.js';
import { fontImports } from './fonts.js';
import { nowMs, wasiImports } from './wasi.js';

let api, memory, counters, timer;
// Borrowed only during the synchronous resource export on the UI worker.
let resourceData;
const decoder = new TextDecoder();
const encoder = new TextEncoder();
const read = (ptr, size) => decoder.decode(new Uint8Array(memory.buffer, ptr, size).slice());
const send = (message, transfer = []) => postMessage(message, transfer);
function reportError(error, phase) {
  // JavaScriptCore's stack can contain only WebAssembly locations. Keep the
  // exception text independent of the stack so the host can show the cause.
  send({ type: 'error', phase, message: String(error), stack: error?.stack });
}
function input(data) {
  const ptr = api.input(data.byteLength);
  new Uint8Array(memory.buffer, ptr, data.byteLength).set(data);
}

// core/editing/ime/text_format.idl:10-21. Match composition_spans in
// platform_web. The common edit without formats needs only the UTF-8 buffer.
const styles = ['none', 'solid', 'dotted', 'dashed', 'wavy'];
const thicknesses = ['none', 'thin', 'thick'];
function imeInput(text, formats) {
  const bytes = encoder.encode(text);
  if (!formats?.length) return input(bytes);
  const data = new Uint8Array(formats.length * 10 + bytes.length);
  const view = new DataView(data.buffer);
  let offset = 0;
  for (const f of formats) {
    view.setUint32(offset, f.rangeStart, true);
    view.setUint32(offset + 4, f.rangeEnd, true);
    view.setUint8(offset + 8, styles.indexOf(f.underlineStyle));
    view.setUint8(offset + 9, thicknesses.indexOf(f.underlineThickness));
    offset += 10;
  }
  data.set(bytes, offset);
  input(data);
}

function keyboardTraits(kind, mode, action) {
  const inputType = ['text', 'textarea', 'password', 'search', 'email', 'number', 'tel', 'url'][kind];
  const inputMode = ['', 'none', 'text', 'tel', 'url', 'email', 'numeric', 'decimal', 'search'][mode];
  const enterKeyHint = ['', 'enter', 'done', 'go', 'next', 'previous', 'search', 'send'][action];
  return { inputType, inputMode, enterKeyHint };
}

const rechrom = {
  now_ms: nowMs,
  realtime_ms: Date.now,
  wake() {
    if (!Atomics.exchange(counters, 1, 1)) send({ type: 'wake' });
  },
  deadline(delay) {
    clearTimeout(timer);
    if (delay >= 0) timer = setTimeout(() => {
      try { api.timer(); } catch (error) { reportError(error, 'timer'); }
    }, Math.min(2147483647, delay));
  },
  browser_message(ptr, length, data, size) {
    send({ type: 'browserMessage', message: { type: read(ptr, length), payload: read(data, size) } });
  },
  title(ptr, length) { send({ type: 'title', value: read(ptr, length) }); },
  cursor(ptr, length) { send({ type: 'cursor', value: read(ptr, length) }); },
  close_window() { send({ type: 'close' }); },
  text_input(editor, sequence, ptr, length, start, end, kind, mode, action,
             x, y, width, height, showImeIfNeeded, request) {
    // Copy the borrowed UTF-16 snapshot before returning to Rust.
    const units = new Uint16Array(memory.buffer, ptr, ptr ? length : 0);
    let value = '';
    for (let i = 0; i < units.length; i += 8192)
      value += String.fromCharCode(...units.subarray(i, i + 8192));
    send({ type: 'text', editor, showImeIfNeeded: !!showImeIfNeeded, state: {
      sequence, request, ...keyboardTraits(kind, mode, action), value: ptr ? value : '•'.repeat(length),
      start, end, caret: { x, y, width, height },
    } });
  },
  prepare_text_input(request, kind, mode, action, focused) {
    send({ type: 'touchEditor', request, target: { ...keyboardTraits(kind, mode, action), focused: !!focused } });
  },
  text_input_end() { send({ type: 'text', state: null }); },
  present_rgba(ptr, width, height, rects, count, id) {
    // Rust owns the shared frame until the UI acknowledges this swap.
    // The rectangle list alone is borrowed for the duration of the import.
    const damage = new Uint32Array(memory.buffer, rects, count * 4).slice();
    send({ type: 'present', ptr, width, height, damage, id }, [damage.buffer]);
  },
  socket_start(id, url, n, origin, len, protocols, size) {
    send({ type: 'socketStart', id, url: read(url, n), origin: read(origin, len),
      protocols: size ? read(protocols, size).split('\n') : [] });
  },
  socket_send(id, kind, code, ptr, size) {
    const data = new Uint8Array(memory.buffer, ptr, size).slice();
    send({ type: 'socketSend', id, kind, code, data }, [data.buffer]);
  },
  socket_release(id) { send({ type: 'socketRelease', id }); },
  fetch_start(id, method, methodLen, url, urlLen, headers, headerLen, body, bodyLen) {
    const fields = new Uint8Array(memory.buffer, headers, headerLen).slice();
    const bytes = new Uint8Array(memory.buffer, body, bodyLen).slice();
    send({ type: 'fetch', id, method: read(method, methodLen), url: read(url, urlLen),
      headers: fields, body: bytes }, [fields.buffer, bytes.buffer]);
  },
  fetch_read(id, max) { send({ type: 'read', id, max }); },
  fetch_copy(ptr, length) {
    if (!(resourceData instanceof Uint8Array) || resourceData.byteLength !== length) return false;
    new Uint8Array(memory.buffer, ptr, length).set(resourceData);
    return true;
  },
  fetch_cancel(id) { send({ type: 'cancel', id }); },
};

// Keep the synchronous codec ABIs. Only the calling Wasm Worker
// waits. The codec Worker replies directly, without a task on this loop.
function codecChannel(type) {
  let port;
  const state = new Int32Array(new SharedArrayBuffer(8));
  function post(request) {
    if (!port) {
      const { port1, port2 } = new MessageChannel();
      send({ type, port: port2 }, [port2]);
      port = port1;
    }
    port.postMessage(request);
  }
  function call(op, request) {
    Atomics.store(state, 0, 0);
    post({ op, state, ...request });
    // Never return borrowed memory to Rust while a copy could still write it.
    let result;
    while ((result = Atomics.load(state, 0)) === 0) Atomics.wait(state, 0, 0);
    return result === 1;
  }
  return { call, state, post, discard: () => post({ op: 'discard' }) };
}

function imageImports() {
  const { call, state, post, discard } = codecChannel('images');
  return {
    supports(ptr, length) {
      return call('supports', { type: read(ptr, length) }) ? state[1] : 0;
    },
    decode(mime, mimeLen, ptr, length, header, headerLen, out, desiredWidth, desiredHeight, rgbStill) {
      return call('decode', {
        type: read(mime, mimeLen), bytes: new Uint8Array(memory.buffer, ptr, length),
        header: headerLen ? new Uint8Array(memory.buffer, header, headerLen) : null,
        info: new Uint32Array(memory.buffer, out, 5), desiredWidth, desiredHeight, rgbStill,
      });
    },
    encode_rgba(width, height, ptr, length, premultiplied, mime, mimeLen, quality) {
      return call('encode', {
        width, height, premultiplied, type: read(mime, mimeLen), quality,
        pixels: new Uint8ClampedArray(memory.buffer, ptr, length),
      }) ? state[1] : 0;
    },
    take_encoded(ptr, length) {
      return call('takeEncoded', { bytes: new Uint8Array(memory.buffer, ptr, length) });
    },
    decode_frame(id, ptr, length, index, width, height, count, out, size) {
      return call('frame', {
        id, bytes: new Uint8Array(memory.buffer, ptr, length), index, width, height, count,
        target: new Uint8Array(memory.buffer, out, size),
      });
    },
    release_animation(id) { post({ op: 'releaseAnimation', id }); },
    copy_rgba(index, ptr, length) {
      const bytes = new Uint8Array(memory.buffer, ptr, length);
      return call('copy', { index, bytes }) ? state[1] >>> 0 : -1;
    },
    discard,
  };
}

function audioImports() {
  const probe = codecChannel('audio');
  const file = codecChannel('audioFile');
  let audible = false;
  const decoders = new Map();
  let nextId = 1;
  const info = ptr => new Float64Array(memory.buffer, ptr, 4);
  return {
    supports(ptr, length) {
      return probe.call('supports', { codec: read(ptr, length), sampleRate: 48000, numberOfChannels: 2 });
    },
    configure(ptr, length, sampleRate, numberOfChannels, extra, size) {
      const channel = codecChannel('audio');
      if (!channel.call('configure', {
        codec: read(ptr, length), sampleRate, numberOfChannels,
        extra: new Uint8Array(memory.buffer, extra, size),
      })) {
        channel.discard();
        return 0;
      }
      const id = nextId++;
      decoders.set(id, channel);
      return id;
    },
    decode(id, ptr, length, timestamp, trimStart, trimEnd, out) {
      return decoders.get(id).call('decode', {
        bytes: new Uint8Array(memory.buffer, ptr, length), timestamp, trimStart, trimEnd, info: info(out),
      });
    },
    drain(id, out) { return decoders.get(id).call('drain', { info: info(out) }); },
    copy_plane(id, index, ptr, length) {
      return (id ? decoders.get(id) : file).call('copy', {
        index, samples: new Float32Array(memory.buffer, ptr, length),
      });
    },
    reset(id) { return decoders.get(id).call('reset'); },
    close_decoder(id) {
      decoders.get(id).discard();
      decoders.delete(id);
    },
    decode_file(ptr, length, rate, out) {
      return file.call('decode', {
        bytes: new Uint8Array(memory.buffer, ptr, length), rate, info: new Uint32Array(memory.buffer, out, 2),
      });
    },
    release_file: file.discard,
    output(ptr, length, rate) {
      // The render thread owns the borrowed slice for this call only.
      const view = new Float32Array(memory.buffer, ptr, length);
      // Skip silent video clocks, preserve all gaps once sound starts.
      audible ||= view.some(value => value !== 0);
      if (!audible) return;
      const samples = view.slice();
      send({ type: 'audioOutput', samples, rate, time: nowMs() }, [samples.buffer]);
    },
  };
}

function videoImports() {
  const probe = codecChannel('video');
  const decoders = new Map();
  let nextId = 1;
  const frameInfo = ptr => new Uint32Array(memory.buffer, ptr, 3);
  return {
    supports(ptr, length) {
      return probe.call('supports', { codec: read(ptr, length) });
    },
    configure(ptr, length, width, height) {
      const channel = codecChannel('video');
      if (!channel.call('configure', { codec: read(ptr, length), width, height })) return 0;
      const id = nextId++;
      decoders.set(id, channel);
      return id;
    },
    decode(id, ptr, length, timestamp, key, out) {
      return decoders.get(id).call('decode', {
        bytes: new Uint8Array(memory.buffer, ptr, length), timestamp, key, info: frameInfo(out),
      });
    },
    flush(id, out) { return decoders.get(id).call('flush', { info: frameInfo(out) }); },
    copy_nv12(id, y, yLen, uv, uvLen, out) {
      return decoders.get(id).call('copy', {
        y: new Uint8Array(memory.buffer, y, yLen),
        uv: new Uint8Array(memory.buffer, uv, uvLen),
        info: frameInfo(out),
      });
    },
    reset(id) { return decoders.get(id).call('reset'); },
    close_decoder(id) {
      decoders.get(id).discard();
      decoders.delete(id);
    },
  };
}

// Hold startup messages until all optional imports are ready. A second
// await between imports would let queued input run before instantiation.
let loading;
self.onmessage = async ({ data: msg }) => {
  let phase = msg.type;
  try {
    if (loading) await loading;
    switch (msg.type) {
      case 'boot': {
        ({ memory, counters } = msg);
        const imports = wasiImports(memory, counters, send);
        imports.text_codec = textCodecImports(memory);
        imports.fonts = fontImports(memory, msg.fonts, msg.fontLineHeight ? send : undefined);
        const modules = new Set(WebAssembly.Module.imports(msg.module).map(i => i.module));
        if (modules.has('images')) imports.images = imageImports();
        if (modules.has('audio')) imports.audio = audioImports();
        if (modules.has('video')) imports.video = videoImports();
        if (modules.has('intl') || modules.has('scriptruntime')) {
          loading = Promise.all([
            modules.has('intl') && import('./intl.js'),
            modules.has('scriptruntime') && import('./scriptruntime.js'),
          ]);
          const [intl, script] = await loading;
          loading = undefined;
          if (intl) imports.intl = intl.intlImports(memory);
          if (script) imports.scriptruntime = script.scriptImports(memory, () => api);
        }
        phase = 'instantiate';
        imports.rechrom = rechrom;
        if (typeof runInspection === 'function') {
          const plugin = msg.inspectionModule;
          rechrom.run_inspection = () => runInspection(plugin);
        }
        api = new WebAssembly.Instance(msg.module, imports).exports;
        if (msg.tid) {
          phase = 'wasi_thread_start';
          if (imports.scriptruntime) {
            // The document thread has a synchronous Rust event loop. Suspend
            // at host microtask checkpoints.
            await WebAssembly.promising(api.wasi_thread_start)(msg.tid, msg.arg);
          } else {
            api.wasi_thread_start(msg.tid, msg.arg);
          }
          send({ type: 'finished' });
          self.close();
          return;
        }
        phase = 'start';
        api._initialize();
        input(encoder.encode(msg.settings.join('\0')));
        if (!api.start(...msg.size, navigator.hardwareConcurrency || 0, ...msg.pointers, msg.initialHeapBytes, msg.maximum)) {
          throw new Error('Rechrom startup failed');
        }
        send({ type: 'ready' });
        break;
      }
      case 'shutdown':
        api.shutdown();
        clearTimeout(timer);
        send({ type: 'finished' });
        self.close();
        return;
      case 'installDevTools':
        try {
          input(msg.html);
          if (!api.install_devtools()) throw new Error('Browser UI unavailable');
          msg.port.postMessage(null);
        } catch (error) {
          msg.port.postMessage(String(error));
        } finally {
          msg.port.close();
        }
        break;
      case 'browserMessage': {
        const kind = encoder.encode(msg.message.type);
        const payload = encoder.encode(msg.message.payload);
        const ptr = api.input(kind.length + payload.length);
        const bytes = new Uint8Array(memory.buffer, ptr, kind.length + payload.length);
        bytes.set(kind);
        bytes.set(payload, kind.length);
        if (!api.send_browser_message(kind.length)) throw new Error('Browser UI is not attached');
        break;
      }
      case 'memoryStats': {
        const report = api.memory_stats?.();
        const sample = report ? JSON.parse(read(Number(report & 0xffffffffn), Number(report >> 32n))) : null;
        // Earlier modules exported just the Rust heap tree.
        const [global, scoped, usable] = Array.isArray(sample) ? sample : [];
        // Usable block sizes include allocator rounding, Rust and direct C.
        const wasiHeap = usable ? { usableBytes: usable[0], skiaNetUsableBytes: usable[1] } : null;
        const instance = scoped?.heap;
        // One browser per memory, backed by Rust Global. Keep the SDK's
        // Rust root view, and expose the actual injected scope separately.
        const children = instance?.children ?? [];
        const heap = global ? {
          id: 0, name: 'Rust', ...global, children,
          directBytes: global.liveBytes - children.reduce((sum, child) => sum + child.liveBytes, 0),
        } : sample;
        send({ type: 'memoryStats', heap, instance, wasiHeap, platform: scoped?.platform, linearBytes: memory.buffer.byteLength });
        break;
      }
      case 'wake':
        Atomics.store(counters, 1, 0);
        api.pump();
        break;
      case 'frame':
        Atomics.store(counters, 2, 0);
        api.frame(msg.timestamp, msg.interval);
        break;
      case 'socketEvent':
        input(msg.data);
        api.socket_event(msg.id, msg.kind, msg.code);
        break;
      case 'resource':
        resourceData = msg.data;
        try {
          api.resource(msg.id, msg.kind, resourceData.byteLength);
        } finally {
          resourceData = undefined;
        }
        break;
      case 'ime':
        imeInput(msg.text, msg.formats);
        api.ime(...msg.args, msg.formats?.length ?? 0);
        break;
      case 'memory_usage':
        send({ type: 'browserMessage', message: { type: 'memory.usage', payload: String(api.memory_usage()) } });
        break;
      case 'memory_open':
        input(encoder.encode(msg.strings[0]));
        if (!api.memory_open?.(...msg.args))
          send({ type: 'browserMessage', message: { type: 'memory.error', payload: String(msg.args[0]) } });
        break;
      case 'memory_reply':
      case 'key': case 'navigate':
        input(encoder.encode(msg.strings.join('\0')));
        api[msg.type](...msg.args);
        break;
      case 'touch':
        if (msg.data) input(msg.data);
        api.touch(...msg.args, msg.data?.byteLength ?? 0, msg.request ?? 0);
        break;
      case 'memory_close':
        api.memory_close?.(...msg.args);
        break;
      case 'mouse': case 'wheel':
      case 'presented': case 'redraw': case 'focus': case 'resize':
        api[msg.type](...msg.args);
        break;
    }
  } catch (error) {
    reportError(error, phase);
  }
};
