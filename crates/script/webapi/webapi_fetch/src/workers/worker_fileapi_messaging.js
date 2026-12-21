// The worker realm's FileReader / FileReaderSync (core/fileapi) and
// BroadcastChannel (modules/broadcastchannel) part of the bootstrap (see
// worker_global_scope.js `__workerInternals`).
//
// FileReader follows file_reader.cc and file_reader_data.cc at 6c1d401f
// over the worker's Blob bytes: a read snapshots the bytes, then its
// loader's callbacks are worker tasks (the file reading task source, here
// zero-delay timer tasks): loadstart, then progress / load / loadend (or
// error / loadend); abort() cancels the loader and fires abort / loadend
// synchronously. FileReaderSync (file_reader_sync.cc) converts at once.
// BroadcastChannel connects through `__workerBroadcastChannel*` to the
// browser process's provider shared with every Window and worker
// (`webapi_fetch::broadcast_channel`); its messages arrive as worker tasks
// (`broadcastmessage`).
(() => {
  'use strict';
  const I = globalThis.__workerInternals;
  if (!I) return;
  const {
    global, exposeGlobal, required, throwDOMException,
    DOMException, EventTarget, MessageEvent, ProgressEvent, st, dispatch, defineEventHandler,
    blobState, TextDecoder, N,
  } = I;
  const NB = {};
  for (const name of ['BroadcastChannelCreate', 'BroadcastChannelPost', 'BroadcastChannelClose']) {
    NB[name] = global['__worker' + name];
    delete global['__worker' + name];
  }
  const info = N.ScopeInfo();

  // ---- core/fileapi/file_reader_data.cc ----
  const toBinaryString = (bytes) => {
    let text = '';
    for (let index = 0; index < bytes.length; index += 0x8000) {
      text += String.fromCharCode.apply(null, bytes.subarray(index, index + 0x8000));
    }
    return text;
  };
  const BASE64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  const base64Encode = (bytes) => {
    let out = '';
    for (let index = 0; index < bytes.length; index += 3) {
      const b0 = bytes[index];
      const b1 = index + 1 < bytes.length ? bytes[index + 1] : 0;
      const b2 = index + 2 < bytes.length ? bytes[index + 2] : 0;
      const n = (b0 << 16) | (b1 << 8) | b2;
      out += BASE64[(n >> 18) & 63] + BASE64[(n >> 12) & 63] +
        (index + 1 < bytes.length ? BASE64[(n >> 6) & 63] : '=') +
        (index + 2 < bytes.length ? BASE64[n & 63] : '=');
    }
    return out;
  };
  // ToDataURL: application/octet-stream when the MIME type is unknown.
  const toDataURL = (bytes, type) =>
    'data:' + (type === '' ? 'application/octet-stream' : type) + ';base64,' + base64Encode(bytes);
  // ToTextString: the supplied encoding when valid, else UTF-8; a BOM
  // always overrides it (TextResourceDecoder).
  const toTextString = (bytes, encoding) => {
    if (bytes.length === 0) return '';
    let label = encoding === undefined ? 'utf-8' : String(encoding).trim();
    if (bytes[0] === 0xEF && bytes[1] === 0xBB && bytes[2] === 0xBF) label = 'utf-8';
    else if (bytes[0] === 0xFE && bytes[1] === 0xFF) label = 'utf-16be';
    else if (bytes[0] === 0xFF && bytes[1] === 0xFE) label = 'utf-16le';
    let decoder;
    try {
      decoder = new TextDecoder(label === '' ? 'utf-8' : label);
    } catch (_) {
      decoder = new TextDecoder('utf-8');
    }
    return decoder.decode(bytes);
  };
  const blobBytes = (blob, interfaceName, member) => {
    const state = blobState.get(blob);
    if (!state) {
      throw new TypeError(`Failed to execute '${member}' on '${interfaceName}': parameter 1 is not of type 'Blob'.`);
    }
    return state;
  };
  const convert = (bytes, readType, encoding, type) => {
    switch (readType) {
      case 'arraybuffer': return bytes.slice().buffer;
      case 'binary': return toBinaryString(bytes);
      case 'text': return toTextString(bytes, encoding);
      default: return toDataURL(bytes, type);
    }
  };

  // ---- core/fileapi/file_reader.cc ----
  const EMPTY = 0, LOADING = 1, DONE = 2;
  const readerState = new WeakMap();
  const readerOf = (reader) => {
    const state = readerState.get(reader);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  // The readers that are loading or firing events (HasPendingActivity).
  const activeReaders = new Set();
  const fire = (reader, type) => {
    const state = readerOf(reader);
    const loader = state.loader;
    const event = loader
      ? new ProgressEvent(type, { lengthComputable: true, loaded: loader.loaded, total: loader.total })
      : new ProgressEvent(type, { lengthComputable: false, loaded: 0, total: 0 });
    st(event).trusted = true;
    dispatch(reader, event);
  };
  const updateActivity = (reader) => {
    const state = readerOf(reader);
    if (state.readyState === LOADING || state.firing > 0) activeReaders.add(reader);
    else activeReaders.delete(reader);
  };
  // FileReader::Terminate: cancel the loader.
  const terminate = (state) => {
    if (state.loader) {
      state.loader = null;
      state.generation++;
    }
    state.readyState = DONE;
    state.result = null;
    state.loadingState = 'none';
  };
  const task = (callback) => N.SetTimer(callback, 0, false);
  function readInternal(reader, blob, readType, member, encoding) {
    const state = readerOf(reader);
    const blobData = blobBytes(blob, 'FileReader', member);
    if (state.readyState === LOADING) {
      throw new DOMException('The object is already busy reading Blobs.', 'InvalidStateError');
    }
    // "Snapshot" the Blob data rather than the Blob itself.
    const bytes = blobData.bytes;
    state.blobType = blobData.type;
    state.readType = readType;
    state.encoding = encoding;
    state.readyState = LOADING;
    state.error = null;
    state.result = null;
    // ExecutePendingRead: a new loader.
    state.loadingState = 'loading';
    state.loader = { bytes, total: bytes.byteLength, loaded: 0, finished: false };
    const generation = ++state.generation;
    updateActivity(reader);
    const current = () => state.generation === generation && state.loadingState === 'loading';
    // FileReader::DidStartLoading.
    task(() => {
      if (!current()) return;
      state.firing++;
      try {
        fire(reader, 'loadstart');
      } finally {
        state.firing--;
        updateActivity(reader);
      }
    });
    // FileReader::DidFinishLoading.
    task(() => {
      if (!current()) return;
      const loader = state.loader;
      loader.loaded = loader.total;
      loader.finished = true;
      state.result = convert(loader.bytes, state.readType, state.encoding, state.blobType);
      state.firing++;
      try {
        state.loadingState = 'none';
        if (loader.loaded > 0) fire(reader, 'progress');
        state.readyState = DONE;
        fire(reader, 'load');
        fire(reader, 'loadend');
      } finally {
        state.firing--;
        updateActivity(reader);
      }
    });
  }
  class FileReader extends EventTarget {
    constructor() {
      super();
      readerState.set(this, {
        readyState: EMPTY, loadingState: 'none', firing: 0, readType: 'binary', encoding: undefined,
        blobType: '', loader: null, generation: 0, result: null, error: null,
      });
    }
    readAsArrayBuffer(blob) {
      required('FileReader', 'readAsArrayBuffer', 1, arguments);
      readInternal(this, blob, 'arraybuffer', 'readAsArrayBuffer');
    }
    readAsBinaryString(blob) {
      required('FileReader', 'readAsBinaryString', 1, arguments);
      readInternal(this, blob, 'binary', 'readAsBinaryString');
    }
    readAsText(blob, encoding = undefined) {
      required('FileReader', 'readAsText', 1, arguments);
      readInternal(this, blob, 'text', 'readAsText', encoding === undefined ? undefined : String(encoding));
    }
    readAsDataURL(blob) {
      required('FileReader', 'readAsDataURL', 1, arguments);
      readInternal(this, blob, 'dataurl', 'readAsDataURL');
    }
    // FileReader::abort.
    abort() {
      const state = readerOf(this);
      if (state.loadingState !== 'loading') return;
      state.loadingState = 'aborted';
      terminate(state);
      state.firing++;
      try {
        state.error = new DOMException('An ongoing operation was aborted, typically with a call to abort().', 'AbortError');
        fire(this, 'abort');
        fire(this, 'loadend');
      } finally {
        state.firing--;
        updateActivity(this);
      }
    }
    get readyState() { return readerOf(this).readyState; }
    // FileReader::result: only once the loader finished and the state is DONE.
    get result() {
      const state = readerOf(this);
      if (state.error || !state.loader || !state.loader.finished || state.readyState !== DONE) return null;
      return state.result;
    }
    get error() { return readerOf(this).error; }
  }
  for (const [name, value] of [['EMPTY', EMPTY], ['LOADING', LOADING], ['DONE', DONE]]) {
    Object.defineProperty(FileReader, name, { value, enumerable: true });
    Object.defineProperty(FileReader.prototype, name, { value, enumerable: true });
  }
  for (const name of ['onloadstart', 'onprogress', 'onload', 'onabort', 'onerror', 'onloadend']) {
    defineEventHandler(FileReader.prototype, name);
  }

  // ---- core/fileapi/file_reader_sync.cc ----
  class FileReaderSync {
    readAsArrayBuffer(blob) {
      required('FileReaderSync', 'readAsArrayBuffer', 1, arguments);
      return convert(blobBytes(blob, 'FileReaderSync', 'readAsArrayBuffer').bytes, 'arraybuffer');
    }
    readAsBinaryString(blob) {
      required('FileReaderSync', 'readAsBinaryString', 1, arguments);
      return convert(blobBytes(blob, 'FileReaderSync', 'readAsBinaryString').bytes, 'binary');
    }
    readAsText(blob, encoding = undefined) {
      required('FileReaderSync', 'readAsText', 1, arguments);
      const bytes = blobBytes(blob, 'FileReaderSync', 'readAsText').bytes;
      return convert(bytes, 'text', encoding === undefined ? undefined : String(encoding));
    }
    readAsDataURL(blob) {
      required('FileReaderSync', 'readAsDataURL', 1, arguments);
      const state = blobBytes(blob, 'FileReaderSync', 'readAsDataURL');
      return convert(state.bytes, 'dataurl', undefined, state.type);
    }
  }

  // ---- modules/broadcastchannel/broadcast_channel.cc ----
  const channelState = new WeakMap();
  const channelOf = (channel) => {
    const state = channelState.get(channel);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  // The connected channels by id: a connected channel stays alive
  // (BroadcastChannel::HasPendingActivity).
  const liveChannels = new Map();
  class BroadcastChannel extends EventTarget {
    constructor(name) {
      required('BroadcastChannel', 'constructor', 1, arguments);
      super();
      const text = String(name);
      const id = NB.BroadcastChannelCreate(text);
      channelState.set(this, { id, name: text, closed: false });
      liveChannels.set(id, this);
    }
    get name() { return channelOf(this).name; }
    postMessage(message) {
      required('BroadcastChannel', 'postMessage', 1, arguments);
      const state = channelOf(this);
      if (state.id === null) {
        if (state.closed) throw new DOMException('Channel is closed', 'InvalidStateError');
        return;
      }
      throwDOMException(NB.BroadcastChannelPost(state.id, message));
    }
    close() {
      const state = channelOf(this);
      state.closed = true;
      if (state.id === null) return;
      NB.BroadcastChannelClose(state.id);
      liveChannels.delete(state.id);
      state.id = null;
    }
  }
  defineEventHandler(BroadcastChannel.prototype, 'onmessage');
  defineEventHandler(BroadcastChannel.prototype, 'onmessageerror');
  // BroadcastChannel::OnMessage: a MessageEvent with the worker's origin.
  N.Register('broadcastmessage', (id, data) => {
    const channel = liveChannels.get(id);
    if (!channel) return;
    const event = new MessageEvent('message', { data, origin: info.origin });
    st(event).trusted = true;
    dispatch(channel, event);
  });
  N.Register('broadcastmessageerror', (id) => {
    const channel = liveChannels.get(id);
    if (!channel) return;
    const event = new MessageEvent('messageerror', { origin: info.origin });
    st(event).trusted = true;
    dispatch(channel, event);
  });

  for (const [name, value] of Object.entries({ FileReader, FileReaderSync, BroadcastChannel })) {
    exposeGlobal(name, value);
  }
})();
