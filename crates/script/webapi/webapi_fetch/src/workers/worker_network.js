// The worker realm's EventSource (modules/eventsource) and WebSocket
// (modules/websockets) part of the bootstrap (see worker_global_scope.js
// `__workerInternals`).
//
// The [Exposed=(Window,Worker)] interfaces over the natives the Window
// binds too (`websocket::DOMWebSocket`, `event_source::EventSource`), run on
// the worker thread by `workers::worker_network`: every member calls
// `__workerNetwork(operation, ...)`, and each networking task's events
// arrive through the `network` callback as (id, state, kind, ...), which
// this part dispatches at the script object. A script object stays
// reachable while its channel lives ([ActiveScriptWrappable]
// HasPendingActivity), through `liveObjects`.
(() => {
  'use strict';
  const global = globalThis;
  const I = global.__workerInternals;
  const network = global.__workerNetwork;
  delete global.__workerNetwork;
  const {
    defineValue, exposeGlobal, illegalConstructor, DOMException, Event, EventTarget, MessageEvent,
    st, dispatch, defineEventHandler, blobState, createBlob, N,
  } = I;

  // The state the natives report: WebSocket [readyState, bufferedAmount,
  // protocol, extensions, url, binaryType], EventSource [readyState, url,
  // withCredentials].
  const slots = new WeakMap();
  const liveObjects = new Map();
  const slotOf = (object) => {
    const slot = slots.get(object);
    if (!slot) throw new TypeError('Illegal invocation');
    return slot;
  };
  const refresh = (slot) => {
    const state = network('state', slot.id);
    if (Array.isArray(state)) slot.state = state;
    return slot.state;
  };
  const failure = (context, result) => {
    if (Array.isArray(result)) {
      throw new DOMException(`${context}: ${result[1]}`, result[0]);
    }
    return result;
  };
  const constructFailure = (name) => `Failed to construct '${name}'`;
  const executeFailure = (name, member) => `Failed to execute '${member}' on '${name}'`;
  // USVString conversion (lone surrogates become U+FFFD).
  const usv = (value) => {
    const text = String(value);
    return typeof text.toWellFormed === 'function' ? text.toWellFormed() : text;
  };
  const defineConstants = (constructor, constants) => {
    for (const [name, value] of constants) {
      Object.defineProperty(constructor, name, { value, enumerable: true });
      Object.defineProperty(constructor.prototype, name, { value, enumerable: true });
    }
  };

  // ---- modules/websockets/close_event.h ----
  class CloseEvent extends Event {
    constructor(type, init = undefined) {
      super(...arguments);
      const options = init === undefined || init === null ? {} : init;
      const state = st(this);
      state.wasClean = options.wasClean === undefined ? false : !!options.wasClean;
      state.code = options.code === undefined ? 0 : (Number(options.code) >>> 0) & 0xffff;
      state.reason = options.reason === undefined ? '' : String(options.reason);
    }
    get wasClean() { return st(this).wasClean; }
    get code() { return st(this).code; }
    get reason() { return st(this).reason; }
  }

  // ---- modules/websockets/dom_websocket.cc ----
  class WebSocket extends EventTarget {
    constructor(url, protocols = undefined) {
      if (arguments.length < 1) {
        throw new TypeError(`${constructFailure('WebSocket')}: 1 argument required, but only 0 present.`);
      }
      super();
      let list = [];
      if (protocols !== undefined) {
        list = protocols !== null && typeof protocols === 'object' && Symbol.iterator in protocols
          ? Array.from(protocols, (protocol) => String(protocol))
          : [String(protocols)];
      }
      const id = failure(constructFailure('WebSocket'), network('websocket', usv(url), ...list));
      const slot = { id, state: [0, 0, '', '', '', 'blob'] };
      slots.set(this, slot);
      liveObjects.set(id, this);
      refresh(slot);
    }
    get url() { return refresh(slotOf(this))[4]; }
    get readyState() { return refresh(slotOf(this))[0]; }
    get bufferedAmount() { return refresh(slotOf(this))[1]; }
    get protocol() { return refresh(slotOf(this))[2]; }
    get extensions() { return refresh(slotOf(this))[3]; }
    get binaryType() { return refresh(slotOf(this))[5]; }
    set binaryType(value) {
      const slot = slotOf(this);
      const type = String(value);
      // An invalid enumeration value is ignored (Web IDL attribute setter).
      if (type !== 'blob' && type !== 'arraybuffer') return;
      network('binarytype', slot.id, type);
      refresh(slot);
    }
    // close(optional [Clamp] unsigned short code, optional USVString reason).
    close(code = undefined, reason = undefined) {
      const slot = slotOf(this);
      let clamped;
      if (code !== undefined) {
        const number = Number(code);
        clamped = Number.isNaN(number) ? 0 : Math.min(Math.max(Math.round(number), 0), 0xffff);
      }
      failure(executeFailure('WebSocket', 'close'),
        network('close', slot.id, clamped, reason === undefined ? undefined : usv(reason)));
      refresh(slot);
    }
    // send(USVString or Blob or ArrayBuffer or ArrayBufferView).
    send(data) {
      const slot = slotOf(this);
      if (arguments.length < 1) {
        throw new TypeError(`${executeFailure('WebSocket', 'send')}: 1 argument required, but only 0 present.`);
      }
      let payload;
      if (data instanceof ArrayBuffer) {
        payload = data.slice(0);
      } else if (ArrayBuffer.isView(data)) {
        payload = data.buffer.slice(data.byteOffset, data.byteOffset + data.byteLength);
      } else if (blobState.has(data)) {
        payload = blobState.get(data).bytes.slice().buffer;
      } else {
        payload = usv(data);
      }
      failure(executeFailure('WebSocket', 'send'), network('send', slot.id, payload));
      refresh(slot);
    }
  }
  defineConstants(WebSocket, [['CONNECTING', 0], ['OPEN', 1], ['CLOSING', 2], ['CLOSED', 3]]);
  for (const name of ['onopen', 'onerror', 'onclose', 'onmessage']) {
    defineEventHandler(WebSocket.prototype, name);
  }

  // ---- modules/eventsource/event_source.cc ----
  class EventSource extends EventTarget {
    constructor(url, eventSourceInitDict = undefined) {
      if (arguments.length < 1) {
        throw new TypeError(`${constructFailure('EventSource')}: 1 argument required, but only 0 present.`);
      }
      super();
      const options = eventSourceInitDict === undefined || eventSourceInitDict === null ? {} : eventSourceInitDict;
      const withCredentials = !!options.withCredentials;
      const id = failure(constructFailure('EventSource'), network('eventsource', usv(url), withCredentials));
      const slot = { id, state: [0, '', withCredentials] };
      slots.set(this, slot);
      liveObjects.set(id, this);
      refresh(slot);
    }
    get url() { return refresh(slotOf(this))[1]; }
    get withCredentials() { return refresh(slotOf(this))[2]; }
    get readyState() { return refresh(slotOf(this))[0]; }
    close() {
      const slot = slotOf(this);
      network('close', slot.id);
      refresh(slot);
      slot.state = [2, slot.state[1], slot.state[2]];
      liveObjects.delete(slot.id);
    }
  }
  defineConstants(EventSource, [['CONNECTING', 0], ['OPEN', 1], ['CLOSED', 2]]);
  for (const name of ['onopen', 'onmessage', 'onerror']) {
    defineEventHandler(EventSource.prototype, name);
  }

  // One event of a networking task, at its object (EventTarget::
  // DispatchEvent from the engine: trusted).
  N.Register('network', (id, state, kind, ...rest) => {
    const object = liveObjects.get(id);
    if (!object) return;
    const slot = slots.get(object);
    if (Array.isArray(state)) slot.state = state;
    let event;
    if (kind === 'event') {
      event = new Event(rest[0]);
    } else if (kind === 'message') {
      const [type, data, origin, lastEventId, blob] = rest;
      const value = blob ? createBlob(new Uint8Array(data), '') : data;
      event = new MessageEvent(type, { data: value, origin, lastEventId });
    } else if (kind === 'close') {
      event = new CloseEvent('close', { wasClean: rest[0], code: rest[1], reason: rest[2] });
    } else {
      return;
    }
    st(event).trusted = true;
    dispatch(object, event);
    // A closed client has no pending activity left.
    const closed = object instanceof WebSocket ? slot.state[0] === 3 : slot.state[0] === 2;
    if (closed) liveObjects.delete(id);
  });

  for (const [name, value] of Object.entries({ CloseEvent, WebSocket, EventSource })) {
    exposeGlobal(name, value);
  }
  void defineValue;
  void illegalConstructor;
})();
