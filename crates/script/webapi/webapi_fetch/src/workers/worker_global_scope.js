// The DedicatedWorkerGlobalScope bootstrap (Rechrom), evaluated once in a
// new worker realm before the worker script (WorkerOrWorkletScriptController::
// Initialize installs the [Global] interface objects of the worker world).
//
// Chromium binds these interfaces through generated V8 bindings over
// core/workers (worker_global_scope.idl, dedicated_worker_global_scope.idl,
// worker_location.idl, worker_navigator.idl), core/dom/events, core/events,
// core/url, modules/encoding, modules/crypto and core/fetch at 6c1d401f.
// Rechrom's generated bindings are bound to a Window's wrapper store, so the
// worker realm installs the [Exposed=Worker] surface here over the worker
// host's native members (`__worker*`, `webapi_fetch::workers::
// worker_global_scope`), which this script captures and removes from the
// global before any worker script runs. Algorithms that need the engine
// (structured serialization, importScripts' load and evaluation, timers,
// fetch's and XMLHttpRequest's transport, URL parsing, the encoding codecs,
// random bytes, exception locations, MessagePort pipes, blob: URL
// registration) stay native. Module scripts and import() are the engine's
// module loader over the worker's module map (`worker_module_map`).
(() => {
  'use strict';
  const global = globalThis;
  const N = {};
  for (const name of [
    'PostMessage', 'Close', 'ImportScripts', 'SetTimer', 'ClearTimer', 'StructuredClone',
    'Fetch', 'ExceptionInfo', 'ForwardError', 'Register', 'ScopeInfo', 'LocationHref', 'Now',
    'ParseURL', 'SetURL', 'EncodeUTF8', 'DecodeUTF8', 'RandomBytes', 'FetchSync',
    'ChannelCreate', 'PortPostMessage', 'PortStart', 'PortClose', 'BlobURLCreate',
    'BlobURLRevoke', 'TextDecoderCreate', 'TextDecoderDecode', 'TextDecoderRelease',
  ]) {
    N[name] = global['__worker' + name];
    delete global['__worker' + name];
  }
  // The realm's generated-binding entry points are unused in a worker.
  for (const name of ['__idlInstall', '__idlRegister', '__idlMember']) {
    delete global[name];
  }
  const info = N.ScopeInfo();

  const defineValue = (object, name, value, enumerable = false) =>
    Object.defineProperty(object, name, { value, writable: true, configurable: true, enumerable });
  const exposeGlobal = (name, value) => defineValue(global, name, value);
  const illegalConstructor = () => {
    throw new TypeError('Illegal constructor');
  };
  const required = (interfaceName, member, count, args) => {
    if (args.length < count) {
      throw new TypeError(
        `Failed to execute '${member}' on '${interfaceName}': ${count} argument${count === 1 ? '' : 's'} required, but only ${args.length} present.`);
    }
  };

  // ---- core/dom/dom_exception.cc ----
  const DOM_EXCEPTION_CODES = {
    IndexSizeError: 1, HierarchyRequestError: 3, WrongDocumentError: 4,
    InvalidCharacterError: 5, NoModificationAllowedError: 7, NotFoundError: 8,
    NotSupportedError: 9, InvalidStateError: 11, SyntaxError: 12,
    InvalidModificationError: 13, NamespaceError: 14, InvalidAccessError: 15,
    TypeMismatchError: 17, SecurityError: 18, NetworkError: 19, AbortError: 20,
    URLMismatchError: 21, QuotaExceededError: 22, TimeoutError: 23,
    InvalidNodeTypeError: 24, DataCloneError: 25,
  };
  // The name and message of each DOMException (its platform object's
  // fields, which structured serialization writes).
  const domExceptionState = new WeakMap();
  class DOMException extends Error {
    constructor(message = '', name = 'Error') {
      const text = String(message);
      const label = String(name);
      super(text);
      defineValue(this, 'name', label);
      domExceptionState.set(this, { name: label, message: text });
    }
    get code() {
      return DOM_EXCEPTION_CODES[this.name] || 0;
    }
  }
  const throwDOMException = (failure) => {
    if (failure) {
      throw new DOMException(failure[1], failure[0]);
    }
  };

  // ---- core/dom/events/event.cc ----
  const eventState = new WeakMap();
  const st = (event) => {
    const state = eventState.get(event);
    if (!state) {
      throw new TypeError('Illegal invocation');
    }
    return state;
  };
  class Event {
    constructor(type, init = undefined) {
      if (arguments.length < 1) {
        throw new TypeError("Failed to construct 'Event': 1 argument required, but only 0 present.");
      }
      const options = init === undefined || init === null ? {} : init;
      eventState.set(this, {
        type: String(type),
        bubbles: !!options.bubbles,
        cancelable: !!options.cancelable,
        composed: !!options.composed,
        defaultPrevented: false,
        passive: false,
        stop: false,
        stopImmediate: false,
        target: null,
        currentTarget: null,
        phase: 0,
        timeStamp: N.Now(),
        trusted: false,
        dispatching: false,
      });
    }
    get type() { return st(this).type; }
    get target() { return st(this).target; }
    get srcElement() { return st(this).target; }
    get currentTarget() { return st(this).currentTarget; }
    get eventPhase() { return st(this).phase; }
    get bubbles() { return st(this).bubbles; }
    get cancelable() { return st(this).cancelable; }
    get composed() { return st(this).composed; }
    get defaultPrevented() { return st(this).defaultPrevented; }
    get returnValue() { return !st(this).defaultPrevented; }
    set returnValue(value) { if (!value) this.preventDefault(); }
    get cancelBubble() { return st(this).stop; }
    set cancelBubble(value) { if (value) st(this).stop = true; }
    get isTrusted() { return st(this).trusted; }
    get timeStamp() { return st(this).timeStamp; }
    composedPath() {
      const state = st(this);
      return state.currentTarget ? [state.currentTarget] : [];
    }
    preventDefault() {
      const state = st(this);
      if (state.cancelable && !state.passive) {
        state.defaultPrevented = true;
      }
    }
    stopPropagation() { st(this).stop = true; }
    stopImmediatePropagation() {
      const state = st(this);
      state.stop = true;
      state.stopImmediate = true;
    }
    initEvent(type, bubbles = false, cancelable = false) {
      const state = st(this);
      if (state.dispatching) return;
      state.type = String(type);
      state.bubbles = !!bubbles;
      state.cancelable = !!cancelable;
      state.defaultPrevented = false;
      state.stop = false;
      state.stopImmediate = false;
    }
  }
  for (const [name, value] of [['NONE', 0], ['CAPTURING_PHASE', 1], ['AT_TARGET', 2], ['BUBBLING_PHASE', 3]]) {
    Object.defineProperty(Event, name, { value, enumerable: true });
    Object.defineProperty(Event.prototype, name, { value, enumerable: true });
  }

  // ---- core/events/message_event.cc ----
  class MessageEvent extends Event {
    constructor(type, init = undefined) {
      super(...arguments);
      const options = init === undefined || init === null ? {} : init;
      const state = st(this);
      state.data = options.data === undefined ? null : options.data;
      state.origin = options.origin === undefined ? '' : String(options.origin);
      state.lastEventId = options.lastEventId === undefined ? '' : String(options.lastEventId);
      state.source = options.source === undefined ? null : options.source;
      state.ports = Object.freeze(options.ports === undefined ? [] : Array.from(options.ports));
    }
    get data() { return st(this).data; }
    get origin() { return st(this).origin; }
    get lastEventId() { return st(this).lastEventId; }
    get source() { return st(this).source; }
    get ports() { return st(this).ports; }
  }

  // ---- core/events/error_event.cc ----
  class ErrorEvent extends Event {
    constructor(type, init = undefined) {
      super(...arguments);
      const options = init === undefined || init === null ? {} : init;
      const state = st(this);
      state.message = options.message === undefined ? '' : String(options.message);
      state.filename = options.filename === undefined ? '' : String(options.filename);
      state.lineno = options.lineno === undefined ? 0 : options.lineno >>> 0;
      state.colno = options.colno === undefined ? 0 : options.colno >>> 0;
      state.error = options.error === undefined ? null : options.error;
    }
    get message() { return st(this).message; }
    get filename() { return st(this).filename; }
    get lineno() { return st(this).lineno; }
    get colno() { return st(this).colno; }
    get error() { return st(this).error; }
  }

  // ---- core/events/promise_rejection_event.cc ----
  class PromiseRejectionEvent extends Event {
    constructor(type, init) {
      super(...arguments);
      const state = st(this);
      state.promise = init ? init.promise : undefined;
      state.reason = init ? init.reason : undefined;
    }
    get promise() { return st(this).promise; }
    get reason() { return st(this).reason; }
  }

  // ---- core/dom/events/event_target.cc ----
  const listenerMaps = new WeakMap();
  const listenersOf = (target, type, create) => {
    let map = listenerMaps.get(target);
    if (!map) {
      if (!create) return undefined;
      map = new Map();
      listenerMaps.set(target, map);
    }
    let list = map.get(type);
    if (!list && create) {
      list = [];
      map.set(type, list);
    }
    return list;
  };
  const flattenCapture = (options) =>
    typeof options === 'boolean' ? options : !!(options !== null && typeof options === 'object' && options.capture);
  class EventTarget {
    addEventListener(type, callback, options = undefined) {
      if (callback === null || callback === undefined) return;
      const target = this ?? global;
      const capture = flattenCapture(options);
      const object = options !== null && typeof options === 'object';
      const once = object && !!options.once;
      const passive = object && !!options.passive;
      const list = listenersOf(target, String(type), true);
      if (list.some((listener) => listener.callback === callback && listener.capture === capture)) return;
      list.push({ callback, capture, once, passive, removed: false });
    }
    removeEventListener(type, callback, options = undefined) {
      const target = this ?? global;
      const capture = flattenCapture(options);
      const list = listenersOf(target, String(type), false);
      if (!list) return;
      const index = list.findIndex((listener) => listener.callback === callback && listener.capture === capture);
      if (index >= 0) {
        list[index].removed = true;
        list.splice(index, 1);
      }
    }
    dispatchEvent(event) {
      required('EventTarget', 'dispatchEvent', 1, arguments);
      const state = eventState.get(event);
      if (!state) {
        throw new TypeError("Failed to execute 'dispatchEvent' on 'EventTarget': parameter 1 is not of type 'Event'.");
      }
      if (state.dispatching) {
        throw new DOMException("Failed to execute 'dispatchEvent' on 'EventTarget': The event is already being dispatched.", 'InvalidStateError');
      }
      state.trusted = false;
      return dispatch(this ?? global, event);
    }
  }
  // EventTarget::FireEventListeners at the target (a worker global scope
  // and the objects of this realm have no event path beyond the target).
  function dispatch(target, event) {
    const state = st(event);
    state.dispatching = true;
    state.stop = false;
    state.stopImmediate = false;
    state.target = target;
    state.currentTarget = target;
    state.phase = 2;
    const list = listenersOf(target, state.type, false);
    if (list) {
      for (const listener of list.slice()) {
        if (listener.removed) continue;
        if (listener.once) {
          listener.removed = true;
          const index = list.indexOf(listener);
          if (index >= 0) list.splice(index, 1);
        }
        state.passive = listener.passive;
        try {
          const callback = listener.callback;
          if (typeof callback === 'function') {
            callback.call(target, event);
          } else if (callback !== null && typeof callback === 'object') {
            const handleEvent = callback.handleEvent;
            if (typeof handleEvent !== 'function') {
              throw new TypeError("The 'handleEvent' property of the event listener is not callable.");
            }
            handleEvent.call(callback, event);
          }
        } catch (error) {
          reportException(error);
        }
        state.passive = false;
        if (state.stopImmediate) break;
      }
    }
    state.dispatching = false;
    state.currentTarget = null;
    state.phase = 0;
    return !state.defaultPrevented;
  }

  // EventHandler / OnErrorEventHandler attributes (core/dom/events/
  // event_target.h DEFINE_ATTRIBUTE_EVENT_LISTENER, js_event_handler.cc).
  const handlerMaps = new WeakMap();
  function defineEventHandler(prototype, name, onError = false, onSet = undefined) {
    const type = name.slice(2);
    Object.defineProperty(prototype, name, {
      configurable: true,
      enumerable: true,
      get() {
        const map = handlerMaps.get(this ?? global);
        const entry = map && map.get(type);
        return entry ? entry.value : null;
      },
      set(value) {
        const target = this ?? global;
        const handler = typeof value === 'function' || (value !== null && typeof value === 'object') ? value : null;
        let map = handlerMaps.get(target);
        if (!map) {
          map = new Map();
          handlerMaps.set(target, map);
        }
        let entry = map.get(type);
        if (handler === null) {
          if (entry) {
            EventTarget.prototype.removeEventListener.call(target, type, entry.listener);
            map.delete(type);
          }
          return;
        }
        if (!entry) {
          entry = { value: null, listener: null };
          entry.listener = (event) => {
            const callback = entry.value;
            if (typeof callback !== 'function') return;
            if (onError && event instanceof ErrorEvent) {
              const result = callback.call(target, event.message, event.filename, event.lineno, event.colno, event.error);
              if (result === true) event.preventDefault();
            } else {
              const result = callback.call(target, event);
              if (result === false) event.preventDefault();
            }
          };
          map.set(type, entry);
          EventTarget.prototype.addEventListener.call(target, type, entry.listener);
        }
        entry.value = handler;
        if (onSet) onSet.call(target);
      },
    });
  }

  // ---- runtime script errors (WorkerGlobalScope::ExceptionThrown) ----
  // The ErrorEvent is dispatched at the global scope first; an uncanceled
  // error reaches the Worker object (DedicatedWorkerObjectProxy::
  // ReportException).
  let reporting = false;
  const uncaught = (message) => {
    const text = String(message);
    return text.startsWith('Uncaught') ? text : 'Uncaught ' + text;
  };
  function reportErrorRecord(message, filename, lineno, colno, error, forward) {
    let canceled = false;
    if (!reporting) {
      reporting = true;
      try {
        const event = new ErrorEvent('error', { message, filename, lineno, colno, error, cancelable: true });
        st(event).trusted = true;
        canceled = !dispatch(global, event);
      } catch (_) {
        canceled = false;
      } finally {
        reporting = false;
      }
    }
    if (!canceled && forward) {
      N.ForwardError(message, filename, lineno, colno);
    }
    return canceled;
  }
  function reportException(error) {
    const details = N.ExceptionInfo(error);
    reportErrorRecord(uncaught(details[0]), details[1], details[2], details[3], error, true);
  }

  // ---- core/workers: WorkerGlobalScope / DedicatedWorkerGlobalScope ----
  class WorkerGlobalScope extends EventTarget {
    constructor() { super(); illegalConstructor(); }
    get self() { return global; }
    get location() { return workerLocation; }
    get navigator() { return workerNavigator; }
    importScripts(...urls) {
      throwDOMException(N.ImportScripts(...urls.map((url) => String(url))));
    }
  }
  for (const name of ['onerror', 'onlanguagechange', 'onrejectionhandled', 'onunhandledrejection']) {
    defineEventHandler(WorkerGlobalScope.prototype, name, name === 'onerror');
  }
  class DedicatedWorkerGlobalScope extends WorkerGlobalScope {
    constructor() { super(); illegalConstructor(); }
    // DedicatedWorkerGlobalScope::postMessage (dedicated_worker_global_
    // scope.cc:413-465): the transfer list's ports travel with the message.
    postMessage(message, transfer = undefined) {
      required('DedicatedWorkerGlobalScope', 'postMessage', 1, arguments);
      const split = splitTransfer(transfer);
      withPlatformTransfer(split, () =>
        throwDOMException(N.PostMessage(message, split.ids.length, ...split.ids, ...split.buffers)));
      neuterPorts(split.ports);
    }
    close() { N.Close(); }
  }
  for (const name of ['onmessage', 'onmessageerror']) {
    defineEventHandler(DedicatedWorkerGlobalScope.prototype, name);
  }
  // The `sequence<object> transfer` argument or StructuredSerializeOptions.
  function transferItems(transfer) {
    if (transfer === undefined || transfer === null) return [];
    if (typeof transfer === 'object' && !(Symbol.iterator in transfer)) {
      const items = transfer.transfer;
      return items === undefined ? [] : Array.from(items);
    }
    return Array.from(transfer);
  }
  // The transferable platform objects a later bootstrap part implements
  // (the worker's ImageBitmap and OffscreenCanvas, `worker_canvas.js`):
  // `extract(item, index, list)` is V8ScriptValueSerializer::
  // ExtractTransferable (true when `item` is one, appended to `list`; it
  // throws the DataCloneError of a detached or duplicate one), `active` the
  // list being serialized (their clone hooks write them as transferred) and
  // `finalize(list)` FinalizeTransfer once the value serialized.
  const platformTransferables = { extract: null, finalize: null, active: null };
  // Serialization may run a getter that starts another transfer.
  let transferringPorts = [];
  function withPlatformTransfer({ platform, ports }, serialize) {
    const previousPorts = transferringPorts;
    transferringPorts = ports;
    const previous = platformTransferables.active;
    platformTransferables.active = platform;
    let result;
    try {
      result = serialize();
    } finally {
      transferringPorts = previousPorts;
      platformTransferables.active = previous;
    }
    if (platform.length && platformTransferables.finalize) platformTransferables.finalize(platform);
    return result;
  }
  // SerializedScriptValue::ExtractTransferables (serialized_script_value.
  // cc): the transfer list splits into MessagePorts, ArrayBuffers and the
  // platform transferables.
  function splitTransfer(transfer) {
    const ids = [];
    const ports = [];
    const buffers = [];
    const platform = [];
    transferItems(transfer).forEach((item, index) => {
      const state = portState.get(item);
      if (state) {
        if (ports.includes(item)) {
          throw new DOMException(`Message port at index ${index} is a duplicate of an earlier port.`, 'DataCloneError');
        }
        if (state.id === null) {
          throw new DOMException(`Port at index ${index} is already neutered.`, 'DataCloneError');
        }
        ports.push(item);
        ids.push(state.id);
      } else if (item instanceof ArrayBuffer) {
        if (buffers.includes(item)) {
          throw new DOMException(`ArrayBuffer at index ${index} is a duplicate of an earlier ArrayBuffer.`, 'DataCloneError');
        }
        buffers.push(item);
      } else if (!(platformTransferables.extract && platformTransferables.extract(item, index, platform))) {
        throw new DOMException(`Value at index ${index} does not have a transferable type.`, 'DataCloneError');
      }
    });
    return { ids, ports, buffers, platform };
  }

  // ---- core/messaging (message_channel.cc, message_port.cc) over the
  // worker's native ports: each port's pipe may cross to another thread
  // (a port transferred to or from the parent Window) ----
  const portState = new WeakMap();
  // Started ports are rooted while entangled (MessagePort::
  // HasPendingActivity); an unstarted port's collection closes its pipe.
  const livePorts = new Map();
  const portRegistry = typeof FinalizationRegistry === 'function'
    ? new FinalizationRegistry((id) => N.PortClose(id))
    : null;
  const portOf = (port) => {
    const state = portState.get(port);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  function createPort(id) {
    const port = Object.create(MessagePort.prototype);
    portState.set(port, { id, started: false });
    if (portRegistry) portRegistry.register(port, id, port);
    return port;
  }
  // MessagePort::Disentangle: a transferred port is neutered.
  function neuterPorts(ports) {
    for (const port of ports) {
      const state = portState.get(port);
      livePorts.delete(state.id);
      if (portRegistry) portRegistry.unregister(port);
      state.id = null;
    }
  }
  class MessagePort extends EventTarget {
    constructor() { super(); illegalConstructor(); }
    postMessage(message, transfer = undefined) {
      required('MessagePort', 'postMessage', 1, arguments);
      const state = portOf(this);
      if (state.id === null) return;
      const split = splitTransfer(transfer);
      if (split.ports.includes(this)) {
        throw new DOMException(`Port at index ${split.ports.indexOf(this)} contains the source port.`, 'DataCloneError');
      }
      withPlatformTransfer(split, () =>
        throwDOMException(N.PortPostMessage(state.id, message, split.ids.length, ...split.ids, ...split.buffers)));
      neuterPorts(split.ports);
    }
    start() {
      const state = portOf(this);
      if (state.id === null || state.started) return;
      state.started = true;
      livePorts.set(state.id, this);
      N.PortStart(state.id);
    }
    close() {
      const state = portOf(this);
      if (state.id === null) return;
      N.PortClose(state.id);
      livePorts.delete(state.id);
      if (portRegistry) portRegistry.unregister(this);
      state.id = null;
    }
  }
  // Setting onmessage starts the port (message_port.h setOnmessage).
  defineEventHandler(MessagePort.prototype, 'onmessage', false, function () { this.start(); });
  defineEventHandler(MessagePort.prototype, 'onmessageerror');
  const channelState = new WeakMap();
  class MessageChannel {
    constructor() {
      const ids = N.ChannelCreate();
      channelState.set(this, { port1: createPort(ids[0]), port2: createPort(ids[1]) });
    }
    get port1() {
      const state = channelState.get(this);
      if (!state) throw new TypeError('Illegal invocation');
      return state.port1;
    }
    get port2() {
      const state = channelState.get(this);
      if (!state) throw new TypeError('Illegal invocation');
      return state.port2;
    }
  }

  // ---- core/workers/worker_location.cc ----
  const URL_PARTS = ['href', 'origin', 'protocol', 'username', 'password', 'host', 'hostname', 'port', 'pathname', 'search', 'hash'];
  class WorkerLocation {
    constructor() { illegalConstructor(); }
    toString() { return N.LocationHref(); }
  }
  URL_PARTS.forEach((name, index) => {
    if (name === 'username' || name === 'password') return;
    Object.defineProperty(WorkerLocation.prototype, name, {
      configurable: true,
      enumerable: true,
      get() { return N.ParseURL(N.LocationHref(), undefined)[index]; },
    });
  });
  const workerLocation = Object.create(WorkerLocation.prototype);

  // ---- core/workers/worker_navigator.cc (NavigatorID, NavigatorLanguage,
  // NavigatorOnLine, NavigatorConcurrentHardware) ----
  class WorkerNavigator {
    constructor() { illegalConstructor(); }
    get appCodeName() { return 'Mozilla'; }
    get appName() { return 'Netscape'; }
    get appVersion() { return info.userAgent.slice(8); }
    get platform() { return info.platform; }
    get product() { return 'Gecko'; }
    get userAgent() { return info.userAgent; }
    get language() { return 'en-US'; }
    get languages() { return ['en-US']; }
    get onLine() { return true; }
    get hardwareConcurrency() { return info.hardwareConcurrency; }
  }
  const workerNavigator = Object.create(WorkerNavigator.prototype);

  // ---- core/url (url.cc, url_search_params.cc) over the native URL parser ----
  const urlState = new WeakMap();
  const urlOf = (url) => {
    const state = urlState.get(url);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  const parseURL = (url, base) => N.ParseURL(String(url), base === undefined ? undefined : String(base));
  class URL {
    constructor(url, base = undefined) {
      required('URL', 'constructor', 1, arguments);
      const parts = parseURL(url, base);
      if (!parts) {
        throw new TypeError(`Failed to construct 'URL': Invalid URL`);
      }
      urlState.set(this, { parts, params: null });
    }
    static canParse(url, base = undefined) { return parseURL(url, base) !== null; }
    static parse(url, base = undefined) {
      const parts = parseURL(url, base);
      if (!parts) return null;
      const result = Object.create(URL.prototype);
      urlState.set(result, { parts, params: null });
      return result;
    }
    get searchParams() {
      const state = urlOf(this);
      if (!state.params) {
        state.params = new URLSearchParams(state.parts[9]);
        searchParamsState.get(state.params).url = this;
      }
      return state.params;
    }
    toString() { return urlOf(this).parts[0]; }
    toJSON() { return urlOf(this).parts[0]; }
  }
  URL_PARTS.forEach((name, index) => {
    const descriptor = {
      configurable: true,
      enumerable: true,
      get() { return urlOf(this).parts[index]; },
    };
    if (name !== 'origin') {
      descriptor.set = function (value) {
        const state = urlOf(this);
        if (name === 'href') {
          const parts = parseURL(value, undefined);
          if (!parts) throw new TypeError(`Failed to set the 'href' property on 'URL': Invalid URL '${value}'.`);
          state.parts = parts;
        } else {
          state.parts = N.ParseURL(N.SetURL(state.parts[0], name, String(value)), undefined) || state.parts;
        }
        if (state.params) {
          searchParamsState.get(state.params).list = parseQuery(state.parts[9]);
        }
      };
    }
    Object.defineProperty(URL.prototype, name, descriptor);
  });

  const searchParamsState = new WeakMap();
  const decodeComponent = (text) => {
    const plus = text.replace(/\+/g, ' ');
    try {
      return decodeURIComponent(plus);
    } catch (_) {
      return plus.replace(/%([0-9A-Fa-f]{2})/g, (match, hex) => String.fromCharCode(parseInt(hex, 16)));
    }
  };
  const encodeComponent = (text) =>
    encodeURIComponent(text).replace(/%20/g, '+').replace(/[!'()~]/g, (c) => '%' + c.charCodeAt(0).toString(16).toUpperCase());
  function parseQuery(query) {
    const text = query.startsWith('?') ? query.slice(1) : query;
    const list = [];
    for (const piece of text.split('&')) {
      if (piece === '') continue;
      const equals = piece.indexOf('=');
      const name = equals < 0 ? piece : piece.slice(0, equals);
      const value = equals < 0 ? '' : piece.slice(equals + 1);
      list.push([decodeComponent(name), decodeComponent(value)]);
    }
    return list;
  }
  const paramsOf = (params) => {
    const state = searchParamsState.get(params);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  const updateURL = (state) => {
    if (!state.url) return;
    const serialized = state.list.map(([name, value]) => encodeComponent(name) + '=' + encodeComponent(value)).join('&');
    const owner = urlOf(state.url);
    owner.parts = N.ParseURL(N.SetURL(owner.parts[0], 'search', serialized), undefined) || owner.parts;
  };
  class URLSearchParams {
    constructor(init = '') {
      let list = [];
      if (typeof init === 'string' || init instanceof String) {
        list = parseQuery(String(init));
      } else if (init !== null && typeof init === 'object') {
        if (typeof init[Symbol.iterator] === 'function') {
          for (const pair of init) {
            const items = Array.from(pair);
            if (items.length !== 2) {
              throw new TypeError("Failed to construct 'URLSearchParams': The provided value cannot be converted to a sequence.");
            }
            list.push([String(items[0]), String(items[1])]);
          }
        } else {
          for (const key of Object.keys(init)) list.push([key, String(init[key])]);
        }
      } else if (init !== undefined) {
        list = parseQuery(String(init));
      }
      searchParamsState.set(this, { list, url: null });
    }
    get size() { return paramsOf(this).list.length; }
    append(name, value) { const state = paramsOf(this); state.list.push([String(name), String(value)]); updateURL(state); }
    delete(name, value = undefined) {
      const state = paramsOf(this);
      name = String(name);
      state.list = state.list.filter(([key, item]) => key !== name || (value !== undefined && item !== String(value)));
      updateURL(state);
    }
    get(name) { const found = paramsOf(this).list.find(([key]) => key === String(name)); return found ? found[1] : null; }
    getAll(name) { return paramsOf(this).list.filter(([key]) => key === String(name)).map(([, value]) => value); }
    has(name, value = undefined) {
      name = String(name);
      return paramsOf(this).list.some(([key, item]) => key === name && (value === undefined || item === String(value)));
    }
    set(name, value) {
      const state = paramsOf(this);
      name = String(name);
      value = String(value);
      const index = state.list.findIndex(([key]) => key === name);
      if (index < 0) {
        state.list.push([name, value]);
      } else {
        state.list[index][1] = value;
        state.list = state.list.filter(([key], position) => key !== name || position === index);
      }
      updateURL(state);
    }
    sort() {
      const state = paramsOf(this);
      state.list = state.list
        .map((pair, index) => [pair, index])
        .sort((a, b) => (a[0][0] < b[0][0] ? -1 : a[0][0] > b[0][0] ? 1 : a[1] - b[1]))
        .map(([pair]) => pair);
      updateURL(state);
    }
    forEach(callback, thisArg = undefined) {
      for (const [name, value] of paramsOf(this).list.slice()) callback.call(thisArg, value, name, this);
    }
    *entries() { for (const [name, value] of paramsOf(this).list.slice()) yield [name, value]; }
    *keys() { for (const [name] of paramsOf(this).list.slice()) yield name; }
    *values() { for (const [, value] of paramsOf(this).list.slice()) yield value; }
    [Symbol.iterator]() { return this.entries(); }
    toString() {
      return paramsOf(this).list.map(([name, value]) => encodeComponent(name) + '=' + encodeComponent(value)).join('&');
    }
  }

  // ---- modules/encoding: TextEncoder (always UTF-8) and TextDecoder over
  // the Window's codec owner (encoding::TextDecoderOwner, every WHATWG
  // Encoding Standard label) ----
  const encodeUTF8 = (text) => new Uint8Array(N.EncodeUTF8(String(text)));
  const bufferOf = (input, interfaceName, member) => {
    if (input instanceof ArrayBuffer) return input;
    if (ArrayBuffer.isView(input)) return input.buffer.slice(input.byteOffset, input.byteOffset + input.byteLength);
    throw new TypeError(`Failed to execute '${member}' on '${interfaceName}': The provided value is not of type '(ArrayBuffer or ArrayBufferView)'.`);
  };
  class TextEncoder {
    get encoding() { return 'utf-8'; }
    encode(input = '') { return encodeUTF8(input); }
    encodeInto(source, destination) {
      const text = String(source);
      let read = 0;
      let written = 0;
      for (const character of text) {
        const bytes = encodeUTF8(character);
        if (written + bytes.length > destination.length) break;
        destination.set(bytes, written);
        written += bytes.length;
        read += character.length;
      }
      return { read, written };
    }
  }
  const decoderState = new WeakMap();
  // A collected TextDecoder releases its native codec.
  const decoderRegistry = typeof FinalizationRegistry === 'function'
    ? new FinalizationRegistry((id) => N.TextDecoderRelease(id))
    : null;
  const decoderOf = (decoder) => {
    const state = decoderState.get(decoder);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  class TextDecoder {
    constructor(label = 'utf-8', options = undefined) {
      const fatal = !!(options && options.fatal);
      const ignoreBOM = !!(options && options.ignoreBOM);
      const created = N.TextDecoderCreate(String(label), fatal, ignoreBOM);
      decoderState.set(this, { id: created[0], encoding: created[1], fatal, ignoreBOM });
      if (decoderRegistry) decoderRegistry.register(this, created[0]);
    }
    get encoding() { return decoderOf(this).encoding; }
    get fatal() { return decoderOf(this).fatal; }
    get ignoreBOM() { return decoderOf(this).ignoreBOM; }
    decode(input = undefined, options = undefined) {
      const state = decoderOf(this);
      const stream = !!(options && options.stream);
      const buffer = input === undefined || input === null
        ? new ArrayBuffer(0)
        : bufferOf(input, 'TextDecoder', 'decode');
      return N.TextDecoderDecode(state.id, buffer, stream);
    }
  }
  // The body's text with `charset` (a response's or an override MIME
  // type's), UTF-8 when absent or unknown.
  const decodeText = (buffer, charset) => {
    if (charset && !/^utf-?8$/i.test(charset)) {
      try {
        return new TextDecoder(charset).decode(buffer);
      } catch (_) {
        // An unknown label falls back to UTF-8.
      }
    }
    return N.DecodeUTF8(buffer, false, false);
  };
  const charsetOf = (contentType) => {
    const match = /;\s*charset\s*=\s*"?([^";\s]+)/i.exec(contentType || '');
    return match ? match[1] : '';
  };

  // ---- core/fileapi (blob.cc, file.cc) and URL.createObjectURL /
  // revokeObjectURL (url_file_api.cc) over the worker's PublicURLManager,
  // which shares the parent's Blob URL store ----
  const blobState = new WeakMap();
  const blobOf = (blob) => {
    const state = blobState.get(blob);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  // Blob::NormalizeType: a type with a character outside U+0020-U+007E is
  // the empty string; otherwise it is lowercased.
  const normalizeType = (type) => {
    const text = String(type);
    return /[^ -~]/.test(text) ? '' : text.toLowerCase();
  };
  const NATIVE_LINE_ENDING = info.platform === 'Win32' ? '\r\n' : '\n';
  // Blob::PopulateBlobData: each part's bytes, a string as UTF-8 (with
  // native line endings when requested).
  function blobBytes(parts, endings, interfaceName) {
    const chunks = [];
    if (parts !== undefined) {
      if (parts === null || typeof parts !== 'object' || typeof parts[Symbol.iterator] !== 'function') {
        throw new TypeError(`Failed to construct '${interfaceName}': The provided value cannot be converted to a sequence.`);
      }
      for (const part of parts) {
        if (part instanceof ArrayBuffer) {
          chunks.push(new Uint8Array(part.slice(0)));
        } else if (ArrayBuffer.isView(part)) {
          chunks.push(new Uint8Array(part.buffer.slice(part.byteOffset, part.byteOffset + part.byteLength)));
        } else if (blobState.has(part)) {
          chunks.push(blobState.get(part).bytes);
        } else {
          let text = String(part);
          if (endings === 'native') text = text.replace(/\r\n|\r|\n/g, NATIVE_LINE_ENDING);
          chunks.push(encodeUTF8(text));
        }
      }
    }
    let total = 0;
    for (const chunk of chunks) total += chunk.byteLength;
    const bytes = new Uint8Array(total);
    let offset = 0;
    for (const chunk of chunks) {
      bytes.set(chunk, offset);
      offset += chunk.byteLength;
    }
    return bytes;
  }
  const createBlob = (bytes, type) => {
    const blob = Object.create(Blob.prototype);
    blobState.set(blob, { bytes, type: normalizeType(type) });
    return blob;
  };
  class Blob {
    constructor(blobParts = undefined, options = undefined) {
      const bag = options === undefined || options === null ? {} : options;
      const endings = bag.endings === undefined ? 'transparent' : String(bag.endings);
      if (endings !== 'transparent' && endings !== 'native') {
        throw new TypeError(`Failed to construct 'Blob': The provided value '${endings}' is not a valid enum value of type EndingType.`);
      }
      blobState.set(this, {
        bytes: blobBytes(blobParts, endings, 'Blob'),
        type: normalizeType(bag.type === undefined ? '' : bag.type),
      });
    }
    get size() { return blobOf(this).bytes.byteLength; }
    get type() { return blobOf(this).type; }
    // Blob::slice (blob.cc): relative start / end clamped to the size.
    slice(start = undefined, end = undefined, contentType = undefined) {
      const bytes = blobOf(this).bytes;
      const size = bytes.byteLength;
      const clamp = (value, fallback) => {
        if (value === undefined) return fallback;
        const number = Math.trunc(Number(value)) || 0;
        return number < 0 ? Math.max(size + number, 0) : Math.min(number, size);
      };
      const from = clamp(start, 0);
      const to = Math.max(clamp(end, size), from);
      return createBlob(bytes.slice(from, to), contentType === undefined ? '' : contentType);
    }
    arrayBuffer() {
      try {
        return Promise.resolve(blobOf(this).bytes.slice().buffer);
      } catch (error) {
        return Promise.reject(error);
      }
    }
    bytes() {
      try {
        return Promise.resolve(blobOf(this).bytes.slice());
      } catch (error) {
        return Promise.reject(error);
      }
    }
    text() {
      try {
        return Promise.resolve(N.DecodeUTF8(blobOf(this).bytes.slice().buffer, false, false));
      } catch (error) {
        return Promise.reject(error);
      }
    }
  }
  class File extends Blob {
    constructor(fileBits, fileName, options = undefined) {
      required('File', 'constructor', 2, arguments);
      super(fileBits, options);
      const bag = options === undefined || options === null ? {} : options;
      const state = blobState.get(this);
      state.name = String(fileName);
      state.lastModified = bag.lastModified === undefined ? Date.now() : Math.trunc(Number(bag.lastModified)) || 0;
    }
    get name() { return blobOf(this).name; }
    get lastModified() { return blobOf(this).lastModified; }
    get webkitRelativePath() { return ''; }
  }

  // ---- core/frame/dom_window_base64.cc (WindowOrWorkerGlobalScope) ----
  const BASE64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  function btoa(data) {
    required('WorkerGlobalScope', 'btoa', 1, arguments);
    const text = String(data);
    let bits = 0;
    let count = 0;
    let output = '';
    for (let index = 0; index < text.length; index++) {
      const code = text.charCodeAt(index);
      if (code > 255) {
        throw new DOMException("Failed to execute 'btoa' on 'WorkerGlobalScope': The string to be encoded contains characters outside of the Latin1 range.", 'InvalidCharacterError');
      }
      bits = (bits << 8) | code;
      count += 8;
      while (count >= 6) {
        count -= 6;
        output += BASE64[(bits >> count) & 63];
      }
      bits &= (1 << count) - 1;
    }
    if (count > 0) output += BASE64[(bits << (6 - count)) & 63];
    while (output.length % 4) output += '=';
    return output;
  }
  function atob(data) {
    required('WorkerGlobalScope', 'atob', 1, arguments);
    let text = String(data).replace(/[\t\n\f\r ]/g, '');
    if (text.length % 4 === 0) text = text.replace(/==?$/, '');
    if (text.length % 4 === 1 || /[^A-Za-z0-9+/]/.test(text)) {
      throw new DOMException("Failed to execute 'atob' on 'WorkerGlobalScope': The string to be decoded is not correctly encoded.", 'InvalidCharacterError');
    }
    let bits = 0;
    let count = 0;
    let output = '';
    for (const character of text) {
      bits = (bits << 6) | BASE64.indexOf(character);
      count += 6;
      if (count >= 8) {
        count -= 8;
        output += String.fromCharCode((bits >> count) & 255);
      }
      bits &= (1 << count) - 1;
    }
    return output;
  }

  // ---- modules/crypto (Crypto.getRandomValues, randomUUID) ----
  const randomBytes = (length) => {
    const bytes = N.RandomBytes(length);
    if (Array.isArray(bytes)) throwDOMException(bytes);
    return new Uint8Array(bytes);
  };
  class Crypto {
    constructor() { illegalConstructor(); }
    getRandomValues(array) {
      required('Crypto', 'getRandomValues', 1, arguments);
      if (!ArrayBuffer.isView(array) || array instanceof DataView || array instanceof Float32Array || array instanceof Float64Array) {
        throw new DOMException("Failed to execute 'getRandomValues' on 'Crypto': The provided ArrayBufferView is of type 'Float32Array', which is not an integer array type.", 'TypeMismatchError');
      }
      if (array.byteLength > 65536) {
        throw new DOMException(`Failed to execute 'getRandomValues' on 'Crypto': The ArrayBufferView's byte length (${array.byteLength}) exceeds the number of bytes of entropy available via this API (65536).`, 'QuotaExceededError');
      }
      new Uint8Array(array.buffer, array.byteOffset, array.byteLength).set(randomBytes(array.byteLength));
      return array;
    }
    randomUUID() {
      const bytes = randomBytes(16);
      bytes[6] = (bytes[6] & 0x0f) | 0x40;
      bytes[8] = (bytes[8] & 0x3f) | 0x80;
      const hex = Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
      return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
    }
  }
  const crypto = Object.create(Crypto.prototype);

  // ---- core/timing (WorkerPerformance: now, timeOrigin) ----
  class Performance extends EventTarget {
    constructor() { super(); illegalConstructor(); }
    now() { return N.Now(); }
    get timeOrigin() { return info.timeOrigin; }
    toJSON() { return { timeOrigin: info.timeOrigin }; }
  }
  const performance = Object.create(Performance.prototype);

  // ---- core/fetch: Headers, Request, Response, fetch() over the worker's
  // transport (global_fetch.cc ScopedFetcher::Fetch) ----
  const headersState = new WeakMap();
  const headersOf = (headers) => {
    const list = headersState.get(headers);
    if (!list) throw new TypeError('Illegal invocation');
    return list;
  };
  class Headers {
    constructor(init = undefined) {
      headersState.set(this, []);
      if (init === undefined || init === null) return;
      if (init instanceof Headers) {
        for (const [name, value] of headersOf(init)) this.append(name, value);
      } else if (typeof init[Symbol.iterator] === 'function') {
        for (const pair of init) {
          const items = Array.from(pair);
          if (items.length !== 2) throw new TypeError("Failed to construct 'Headers': Invalid value");
          this.append(items[0], items[1]);
        }
      } else {
        for (const key of Object.keys(init)) this.append(key, init[key]);
      }
    }
    append(name, value) { headersOf(this).push([String(name).toLowerCase(), String(value).trim()]); }
    delete(name) {
      const key = String(name).toLowerCase();
      headersState.set(this, headersOf(this).filter(([item]) => item !== key));
    }
    get(name) {
      const key = String(name).toLowerCase();
      const values = headersOf(this).filter(([item]) => item === key).map(([, value]) => value);
      return values.length ? values.join(', ') : null;
    }
    has(name) { const key = String(name).toLowerCase(); return headersOf(this).some(([item]) => item === key); }
    set(name, value) { this.delete(name); this.append(name, value); }
    getSetCookie() { return []; }
    forEach(callback, thisArg = undefined) { for (const [name, value] of this) callback.call(thisArg, value, name, this); }
    *entries() {
      const names = [...new Set(headersOf(this).map(([name]) => name))].sort();
      for (const name of names) yield [name, this.get(name)];
    }
    *keys() { for (const [name] of this.entries()) yield name; }
    *values() { for (const [, value] of this.entries()) yield value; }
    [Symbol.iterator]() { return this.entries(); }
  }
  const bodyState = new WeakMap();
  // The streams bootstrap installs the body buffer operations before any
  // worker script runs. Body::body / IsBodyUsed (body.cc:377-392,435-443).
  const bodyStreams = {};
  const bodyUsed = (state) => state.used || !!state.stream?.disturbed;
  const bodyLocked = (state) => !!state.stream && bodyStreams.isLocked(state.stream);
  const requireUnusedBody = (state) => {
    if (bodyLocked(state) || bodyUsed(state)) throw new TypeError('Body has already been consumed.');
  };
  const extractBody = (body, headers) => {
    if (body === undefined || body === null) return null;
    if (body instanceof ArrayBuffer) return body.slice(0);
    if (ArrayBuffer.isView(body)) return body.buffer.slice(body.byteOffset, body.byteOffset + body.byteLength);
    if (body instanceof URLSearchParams) {
      if (!headers.has('content-type')) headers.set('content-type', 'application/x-www-form-urlencoded;charset=UTF-8');
      return N.EncodeUTF8(body.toString());
    }
    if (blobState.has(body)) {
      const state = blobState.get(body);
      if (!headers.has('content-type') && state.type) headers.set('content-type', state.type);
      return state.bytes.slice().buffer;
    }
    if (!headers.has('content-type')) headers.set('content-type', 'text/plain;charset=UTF-8');
    return N.EncodeUTF8(String(body));
  };
  const consume = (object) => {
    const state = bodyState.get(object);
    if (!state) return Promise.reject(new TypeError('Illegal invocation'));
    if (state.body === null) return Promise.resolve(new ArrayBuffer(0));
    if (bodyLocked(state)) return Promise.reject(new TypeError('body stream is locked'));
    if (bodyUsed(state)) return Promise.reject(new TypeError('body stream already read'));
    state.used = true;
    if (state.stream) bodyStreams.lockAndDisturb(state.stream);
    return Promise.resolve(state.body.slice(0));
  };
  const Body = {
    get body() {
      const state = bodyState.get(this);
      if (state.body === null) return null;
      if (!state.stream) {
        state.stream = bodyStreams.fromBytes(new Uint8Array(state.body));
        if (state.used) bodyStreams.lockAndDisturb(state.stream);
      }
      return state.stream.object;
    },
    get bodyUsed() { return bodyUsed(bodyState.get(this)); },
    arrayBuffer() { return consume(this); },
    text() { return consume(this).then((buffer) => N.DecodeUTF8(buffer, false, false)); },
    // A promise-returning operation rejects rather than throws (Web IDL
    // 3.7.7; Blink's ExceptionToRejectPromiseScope): the receiver check is
    // consume()'s, never a synchronous property read on `this`.
    json() { return consume(this).then((buffer) => JSON.parse(N.DecodeUTF8(buffer, false, false))); },
    bytes() { return consume(this).then((buffer) => new Uint8Array(buffer)); },
    // Body::blob (body.cc): the Blob's type is the Content-Type header's.
    blob() {
      const state = bodyState.get(this);
      const headers = state ? state.headers || this.headers : null;
      return consume(this).then((buffer) =>
        createBlob(new Uint8Array(buffer), (headers && headers.get('content-type')) || ''));
    },
  };
  class Request {
    constructor(input, init = undefined) {
      required('Request', 'constructor', 1, arguments);
      const options = init === undefined || init === null ? {} : init;
      let url;
      let method = 'GET';
      let headers;
      let body = null;
      if (input instanceof Request) {
        url = input.url;
        method = input.method;
        headers = new Headers(input.headers);
        body = bodyState.get(input).body;
      } else {
        const parts = parseURL(input, N.LocationHref());
        if (!parts) throw new TypeError(`Failed to construct 'Request': Failed to parse URL from ${input}`);
        url = parts[0];
        headers = new Headers();
      }
      if (options.method !== undefined) method = String(options.method).toUpperCase();
      if (options.headers !== undefined) headers = new Headers(options.headers);
      const initBody = options.body;
      if (initBody !== undefined && initBody !== null) {
        if (method === 'GET' || method === 'HEAD') {
          throw new TypeError("Failed to construct 'Request': Request with GET/HEAD method cannot have body.");
        }
        body = extractBody(initBody, headers);
      } else if (body !== null) {
        requireUnusedBody(bodyState.get(input));
      }
      // Request's signal follows the init's or the input request's
      // (request.cc: the new signal is a dependent of that signal).
      let parentSignal = input instanceof Request ? input.signal : null;
      if (options.signal !== undefined) {
        if (options.signal !== null && !signalState.has(options.signal)) {
          throw new TypeError("Failed to construct 'Request': member signal is not of type AbortSignal.");
        }
        parentSignal = options.signal;
      }
      defineValue(this, 'url', url, true);
      defineValue(this, 'method', method, true);
      for (const [key, fallback] of [['mode', 'cors'], ['credentials', 'same-origin'],
                                    ['redirect', 'follow'], ['referrerPolicy', ''], ['cache', 'default']]) {
        const inherited = input instanceof Request ? input[key] : fallback;
        const value = options[key] === undefined ? inherited : String(options[key]);
        if (key === 'mode' && !['cors', 'same-origin', 'no-cors'].includes(value)) {
          throw new TypeError('Invalid request mode');
        }
        defineValue(this, key, value, true);
      }
      defineValue(this, 'headers', headers, true);
      defineValue(this, 'signal', parentSignal ? createDependentSignal([parentSignal]) : createSignal(), true);
      bodyState.set(this, { body, used: false });
    }
    clone() { return new Request(this); }
  }
  class Response {
    constructor(body = null, init = undefined) {
      const options = init === undefined || init === null ? {} : init;
      const headers = new Headers(options.headers);
      const status = options.status === undefined ? 200 : options.status >>> 0;
      if (status < 200 || status > 599) {
        throw new RangeError(`Failed to construct 'Response': The status provided (${status}) is outside the range [200, 599].`);
      }
      const state = { body: extractBody(body, headers), used: false, status, statusText: options.statusText === undefined ? '' : String(options.statusText), url: '', headers, type: 'default' };
      bodyState.set(this, state);
    }
    get status() { return bodyState.get(this).status; }
    get ok() { const status = bodyState.get(this).status; return status >= 200 && status < 300; }
    get statusText() { return bodyState.get(this).statusText; }
    get headers() { return bodyState.get(this).headers; }
    get url() { return bodyState.get(this).url; }
    get redirected() { return !!bodyState.get(this).redirected; }
    get type() { return bodyState.get(this).type; }
    clone() {
      const state = bodyState.get(this);
      // Response::clone (response.cc:516-523). Each copy reads its own
      // stream over the buffered bytes, even if body was already accessed.
      requireUnusedBody(state);
      const copy = Object.create(Response.prototype);
      bodyState.set(copy, { ...state, stream: undefined, headers: new Headers(state.headers), body: state.body === null ? null : state.body.slice(0) });
      return copy;
    }
    static error() {
      const response = new Response(null, { status: 200 });
      Object.assign(bodyState.get(response), { status: 0, type: 'error' });
      return response;
    }
    static json(data, init = undefined) {
      const response = new Response(JSON.stringify(data), init);
      response.headers.set('content-type', 'application/json');
      return response;
    }
  }
  for (const target of [Request.prototype, Response.prototype]) {
    Object.defineProperties(target, Object.getOwnPropertyDescriptors(Body));
  }
  // FetchManager::Fetch: an aborted request signal rejects the promise with
  // the signal's reason (FetchManager::Loader::Abort); the load's late
  // completion is then dropped.
  function fetch(input, init = undefined) {
    try {
      const request = new Request(input, init);
      const signal = signalOf(request.signal);
      if (signal.aborted) return Promise.reject(signal.reason);
      const flat = [];
      for (const [name, value] of request.headers) flat.push(name, value);
      const body = bodyState.get(request).body;
      return new Promise((resolve, reject) => {
        let settled = false;
        signal.algorithms.push(() => {
          if (settled) return;
          settled = true;
          reject(signal.reason);
        });
        N.Fetch(request.url, request.method, body === null ? undefined : body,
                request.mode, request.credentials, request.redirect, request.referrerPolicy, request.cache, ...flat).then((result) => {
          if (settled) return;
          settled = true;
          const response = Object.create(Response.prototype);
          const headers = new Headers();
          for (let index = 0; index + 1 < result[3].length; index += 2) headers.append(result[3][index], result[3][index + 1]);
          bodyState.set(response, {
            body: result[7] ? null : result[4], redirected: result[6],
            used: false, status: result[0], statusText: result[1], url: result[2], headers, type: result[5],
          });
          resolve(response);
        }, (error) => {
          if (settled) return;
          settled = true;
          reject(error);
        });
      });
    } catch (error) {
      // GlobalFetch::fetch runs Request::Create on fetch's own
      // ExceptionState (global_fetch.cc:79-85): a Request construction
      // failure carries fetch's ExceptionContext, not the constructor's.
      // An author exception (a RequestInit getter's) rejects unchanged.
      const requestContext = "Failed to construct 'Request': ";
      if (error !== null && typeof error === 'object' && typeof error.message === 'string' &&
          error.message.startsWith(requestContext)) {
        error.message = "Failed to execute 'fetch' on 'WorkerGlobalScope': " +
          error.message.slice(requestContext.length);
      }
      return Promise.reject(error);
    }
  }

  // ---- core/dom/abort_controller.cc, abort_signal.cc ----
  const signalState = new WeakMap();
  const signalOf = (signal) => {
    const state = signalState.get(signal);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  function createSignal() {
    const signal = Object.create(AbortSignal.prototype);
    signalState.set(signal, { aborted: false, reason: undefined, algorithms: [], dependents: [] });
    return signal;
  }
  // AbortSignal::Any (abort_signal.cc): a composite signal, aborted at once
  // when a source is, else a dependent of every source.
  function createDependentSignal(signals) {
    const signal = createSignal();
    const state = signalState.get(signal);
    for (const source of signals) {
      const sourceState = signalOf(source);
      if (sourceState.aborted) {
        state.aborted = true;
        state.reason = sourceState.reason;
        return signal;
      }
    }
    for (const source of signals) signalOf(source).dependents.push(signal);
    return signal;
  }
  // AbortSignal::SignalAbort: the reason, the dependents' aborts, then the
  // abort algorithms and the `abort` event of each signal in order.
  function signalAbort(signal, reason) {
    const state = signalOf(signal);
    if (state.aborted) return;
    state.aborted = true;
    state.reason = reason === undefined
      ? new DOMException('signal is aborted without reason', 'AbortError')
      : reason;
    const aborted = [signal];
    for (const dependent of state.dependents) {
      const dependentState = signalState.get(dependent);
      if (!dependentState.aborted) {
        dependentState.aborted = true;
        dependentState.reason = state.reason;
        aborted.push(dependent);
      }
    }
    state.dependents = [];
    for (const target of aborted) {
      const targetState = signalState.get(target);
      const algorithms = targetState.algorithms;
      targetState.algorithms = [];
      for (const algorithm of algorithms) {
        try {
          algorithm();
        } catch (error) {
          reportException(error);
        }
      }
      const event = new Event('abort');
      st(event).trusted = true;
      dispatch(target, event);
    }
  }
  class AbortSignal extends EventTarget {
    constructor() { super(); illegalConstructor(); }
    static abort(reason = undefined) {
      const signal = createSignal();
      const state = signalState.get(signal);
      state.aborted = true;
      state.reason = reason === undefined
        ? new DOMException('signal is aborted without reason', 'AbortError')
        : reason;
      return signal;
    }
    static timeout(milliseconds) {
      required('AbortSignal', 'timeout', 1, arguments);
      const signal = createSignal();
      N.SetTimer(() => signalAbort(signal, new DOMException('signal timed out', 'TimeoutError')),
        Number(milliseconds) || 0, false);
      return signal;
    }
    static any(signals) {
      required('AbortSignal', 'any', 1, arguments);
      return createDependentSignal(Array.from(signals));
    }
    get aborted() { return signalOf(this).aborted; }
    get reason() { return signalOf(this).reason; }
    throwIfAborted() {
      const state = signalOf(this);
      if (state.aborted) throw state.reason;
    }
  }
  defineEventHandler(AbortSignal.prototype, 'onabort');
  const controllerState = new WeakMap();
  class AbortController {
    constructor() { controllerState.set(this, createSignal()); }
    get signal() {
      const signal = controllerState.get(this);
      if (!signal) throw new TypeError('Illegal invocation');
      return signal;
    }
    abort(reason = undefined) { signalAbort(this.signal, reason); }
  }

  // ---- core/events/progress_event.cc ----
  class ProgressEvent extends Event {
    constructor(type, init = undefined) {
      super(...arguments);
      const options = init === undefined || init === null ? {} : init;
      const state = st(this);
      state.lengthComputable = !!options.lengthComputable;
      state.loaded = Number(options.loaded) || 0;
      state.total = Number(options.total) || 0;
    }
    get lengthComputable() { return st(this).lengthComputable; }
    get loaded() { return st(this).loaded; }
    get total() { return st(this).total; }
  }

  // ---- core/xmlhttprequest (xml_http_request.cc) over the worker's fetch
  // context: an asynchronous request is a load of the worker's transport
  // settled in its own task, a synchronous one blocks the worker
  // (kRequestSynchronously, allowed in workers with any responseType) ----
  let constructingXHR = false;
  class XMLHttpRequestEventTarget extends EventTarget {
    constructor() {
      super();
      if (!constructingXHR) illegalConstructor();
    }
  }
  for (const name of ['onloadstart', 'onprogress', 'onabort', 'onerror', 'onload', 'ontimeout', 'onloadend']) {
    defineEventHandler(XMLHttpRequestEventTarget.prototype, name);
  }
  class XMLHttpRequestUpload extends XMLHttpRequestEventTarget {
    constructor() { super(); illegalConstructor(); }
  }
  const XHR_STATES = { UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 };
  const FORBIDDEN_METHODS = ['CONNECT', 'TRACE', 'TRACK'];
  const NORMALIZED_METHODS = ['DELETE', 'GET', 'HEAD', 'OPTIONS', 'POST', 'PUT'];
  const xhrState = new WeakMap();
  const xhrOf = (xhr) => {
    const state = xhrState.get(xhr);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  const fireXHR = (target, type, progress) => {
    const event = progress ? new ProgressEvent(type, progress) : new Event(type);
    st(event).trusted = true;
    dispatch(target, event);
  };
  // XMLHttpRequest::DispatchProgressEventFromSnapshot (xml_http_request.cc:
  // 1270-1295). The expected length can differ from the decoded body size.
  const xhrProgress = (record) => {
    const loaded = record[4].byteLength;
    const expected = record[8];
    const lengthComputable = expected > 0 && loaded <= expected;
    return { lengthComputable, loaded, total: lengthComputable ? expected : 0 };
  };
  class XMLHttpRequest extends XMLHttpRequestEventTarget {
    constructor() {
      constructingXHR = true;
      try {
        super();
      } finally {
        constructingXHR = false;
      }
      xhrState.set(this, {
        readyState: 0, method: 'GET', url: '', async: true, requestHeaders: [], send: false,
        error: false, response: null, responseType: '', timeout: 0, withCredentials: false,
        overrideMime: '', generation: 0, upload: Object.create(XMLHttpRequestUpload.prototype),
      });
    }
    get readyState() { return xhrOf(this).readyState; }
    get upload() { return xhrOf(this).upload; }
    get timeout() { return xhrOf(this).timeout; }
    set timeout(value) { xhrOf(this).timeout = Number(value) >>> 0; }
    get withCredentials() { return xhrOf(this).withCredentials; }
    set withCredentials(value) {
      const state = xhrOf(this);
      if ((state.readyState !== 0 && state.readyState !== 1) || state.send) {
        throw new DOMException("Failed to set the 'withCredentials' property on 'XMLHttpRequest': The value may only be set if the object's state is UNSENT or OPENED.", 'InvalidStateError');
      }
      state.withCredentials = !!value;
    }
    get responseType() { return xhrOf(this).responseType; }
    set responseType(value) {
      const state = xhrOf(this);
      const type = String(value);
      if (!['', 'arraybuffer', 'blob', 'document', 'json', 'text'].includes(type)) return;
      if (state.readyState === 3 || state.readyState === 4) {
        throw new DOMException("Failed to set the 'responseType' property on 'XMLHttpRequest': The response type cannot be set if the object's state is LOADING or DONE.", 'InvalidStateError');
      }
      // A worker has no Document responses.
      if (type !== 'document') state.responseType = type;
    }
    // XMLHttpRequest::open (xml_http_request.cc:640-760).
    open(method, url, async = true, username = undefined, password = undefined) {
      required('XMLHttpRequest', 'open', 2, arguments);
      const state = xhrOf(this);
      let name = String(method);
      if (!/^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/.test(name)) {
        throw new DOMException(`Failed to execute 'open' on 'XMLHttpRequest': '${name}' is not a valid HTTP method.`, 'SyntaxError');
      }
      const upper = name.toUpperCase();
      if (FORBIDDEN_METHODS.includes(upper)) {
        throw new DOMException(`Failed to execute 'open' on 'XMLHttpRequest': '${name}' HTTP method is unsupported.`, 'SecurityError');
      }
      if (NORMALIZED_METHODS.includes(upper)) name = upper;
      const parts = parseURL(url, N.LocationHref());
      if (!parts) {
        throw new DOMException(`Failed to execute 'open' on 'XMLHttpRequest': Invalid URL`, 'SyntaxError');
      }
      let href = parts[0];
      if (arguments.length > 3 && (username !== undefined && username !== null || password !== undefined && password !== null)) {
        let changed = href;
        if (username !== undefined && username !== null) changed = N.SetURL(changed, 'username', String(username)) || changed;
        if (password !== undefined && password !== null) changed = N.SetURL(changed, 'password', String(password)) || changed;
        href = changed;
      }
      state.generation++;
      Object.assign(state, {
        method: name, url: href, async: arguments.length < 3 ? true : !!async, requestHeaders: [],
        send: false, error: false, response: null, overrideMime: '',
      });
      if (state.readyState !== 1) {
        state.readyState = 1;
        fireXHR(this, 'readystatechange');
      }
    }
    setRequestHeader(name, value) {
      required('XMLHttpRequest', 'setRequestHeader', 2, arguments);
      const state = xhrOf(this);
      if (state.readyState !== 1 || state.send) {
        throw new DOMException("Failed to execute 'setRequestHeader' on 'XMLHttpRequest': The object's state must be OPENED.", 'InvalidStateError');
      }
      const key = String(name).toLowerCase();
      const text = String(value).trim();
      const existing = state.requestHeaders.find((header) => header[0] === key);
      if (existing) existing[1] += ', ' + text;
      else state.requestHeaders.push([key, text]);
    }
    overrideMimeType(mime) {
      const state = xhrOf(this);
      if (state.readyState === 3 || state.readyState === 4) {
        throw new DOMException("Failed to execute 'overrideMimeType' on 'XMLHttpRequest': MimeType cannot be overridden when the state is LOADING or DONE.", 'InvalidStateError');
      }
      state.overrideMime = String(mime);
    }
    // XMLHttpRequest::send (xml_http_request.cc:780-1160).
    send(body = null) {
      const state = xhrOf(this);
      if (state.readyState !== 1 || state.send) {
        throw new DOMException("Failed to execute 'send' on 'XMLHttpRequest': The object's state must be OPENED.", 'InvalidStateError');
      }
      const headers = new Headers(state.requestHeaders);
      const payload = state.method === 'GET' || state.method === 'HEAD' || body === null || body === undefined
        ? null
        : extractBody(body, headers);
      const flat = [];
      for (const [name, value] of headers) flat.push(name, value);
      const finish = (record) => {
        state.response = record;
        state.error = false;
      };
      if (!state.async) {
        state.send = true;
        const record = N.FetchSync(state.url, state.method, payload === null ? undefined : payload,
            'xhr', state.withCredentials ? 'include' : 'same-origin', 'follow', '', 'default', ...flat);
        state.send = false;
        state.readyState = 4;
        if (record === null) {
          state.error = true;
          fireXHR(this, 'readystatechange');
          throw new DOMException(`Failed to execute 'send' on 'XMLHttpRequest': Failed to load '${state.url}'.`, 'NetworkError');
        }
        finish(record);
        fireXHR(this, 'readystatechange');
        const progress = xhrProgress(record);
        fireXHR(this, 'load', progress);
        fireXHR(this, 'loadend', progress);
        return;
      }
      state.send = true;
      const generation = state.generation;
      fireXHR(this, 'loadstart', { loaded: 0, total: 0 });
      const current = () => state.generation === generation && state.send;
      const fail = (type) => {
        state.send = false;
        state.error = true;
        state.response = null;
        state.readyState = 4;
        fireXHR(this, 'readystatechange');
        fireXHR(this, type, { loaded: 0, total: 0 });
        fireXHR(this, 'loadend', { loaded: 0, total: 0 });
      };
      if (state.timeout > 0) {
        N.SetTimer(() => {
          if (current()) {
            state.generation++;
            fail('timeout');
          }
        }, state.timeout, false);
      }
      N.Fetch(state.url, state.method, payload === null ? undefined : payload,
            'xhr', state.withCredentials ? 'include' : 'same-origin', 'follow', '', 'default', ...flat).then((record) => {
        if (!current()) return;
        finish(record);
        state.readyState = 2;
        fireXHR(this, 'readystatechange');
        if (!current()) return;
        // DidReceiveData skips TrackProgress on empty input. DidFinishLoading
        // still reaches DONE (xml_http_request.cc:1874-1929, 1680-1726).
        const progress = xhrProgress(record);
        if (progress.loaded > 0) {
          state.readyState = 3;
          fireXHR(this, 'readystatechange');
          if (!current()) return;
          fireXHR(this, 'progress', progress);
          if (!current()) return;
        }
        state.send = false;
        state.readyState = 4;
        fireXHR(this, 'readystatechange');
        fireXHR(this, 'load', progress);
        fireXHR(this, 'loadend', progress);
      }, () => {
        if (current()) fail('error');
      });
    }
    // XMLHttpRequest::abort (xml_http_request.cc:1170-1210).
    abort() {
      const state = xhrOf(this);
      state.generation++;
      const sending = state.send;
      state.send = false;
      state.response = null;
      if ((state.readyState === 1 && sending) || state.readyState === 2 || state.readyState === 3) {
        state.error = true;
        state.readyState = 4;
        fireXHR(this, 'readystatechange');
        fireXHR(this, 'abort', { loaded: 0, total: 0 });
        fireXHR(this, 'loadend', { loaded: 0, total: 0 });
      }
      if (state.readyState === 4) state.readyState = 0;
    }
    get status() {
      const state = xhrOf(this);
      return state.response && !state.error && state.readyState >= 2 ? state.response[0] : 0;
    }
    get statusText() {
      const state = xhrOf(this);
      return state.response && !state.error && state.readyState >= 2 ? state.response[1] : '';
    }
    get responseURL() {
      const state = xhrOf(this);
      return state.response && !state.error ? state.response[2] : '';
    }
    getResponseHeader(name) {
      required('XMLHttpRequest', 'getResponseHeader', 1, arguments);
      const state = xhrOf(this);
      if (!state.response || state.error || state.readyState < 2) return null;
      const key = String(name).toLowerCase();
      if (key === 'set-cookie' || key === 'set-cookie2') return null;
      const list = state.response[3];
      const values = [];
      for (let index = 0; index + 1 < list.length; index += 2) {
        if (String(list[index]).toLowerCase() === key) values.push(list[index + 1]);
      }
      return values.length ? values.join(', ') : null;
    }
    getAllResponseHeaders() {
      const state = xhrOf(this);
      if (!state.response || state.error || state.readyState < 2) return '';
      const list = state.response[3];
      const merged = new Map();
      for (let index = 0; index + 1 < list.length; index += 2) {
        const key = String(list[index]).toLowerCase();
        if (key === 'set-cookie' || key === 'set-cookie2') continue;
        merged.set(key, merged.has(key) ? merged.get(key) + ', ' + list[index + 1] : String(list[index + 1]));
      }
      return [...merged.keys()].sort().map((key) => `${key}: ${merged.get(key)}\r\n`).join('');
    }
    // The response MIME type (an override wins over Content-Type).
    get responseText() {
      const state = xhrOf(this);
      if (state.responseType !== '' && state.responseType !== 'text') {
        throw new DOMException(`Failed to read the 'responseText' property from 'XMLHttpRequest': The value is only accessible if the object's 'responseType' is '' or 'text' (was '${state.responseType}').`, 'InvalidStateError');
      }
      if (!state.response || state.error || state.readyState < 3) return '';
      return decodeText(state.response[4], charsetOf(state.overrideMime || this.getResponseHeader('content-type')));
    }
    get response() {
      const state = xhrOf(this);
      if (state.responseType === '' || state.responseType === 'text') return this.responseText;
      if (!state.response || state.error || state.readyState !== 4) return null;
      if (state.cached !== undefined && state.cachedFor === state.response) return state.cached;
      let value = null;
      if (state.responseType === 'arraybuffer') {
        value = state.response[4].slice(0);
      } else if (state.responseType === 'blob') {
        value = createBlob(new Uint8Array(state.response[4].slice(0)),
          state.overrideMime || this.getResponseHeader('content-type') || '');
      } else if (state.responseType === 'json') {
        try {
          value = JSON.parse(N.DecodeUTF8(state.response[4], false, false));
        } catch (_) {
          value = null;
        }
      }
      state.cached = value;
      state.cachedFor = state.response;
      return value;
    }
  }
  defineEventHandler(XMLHttpRequest.prototype, 'onreadystatechange');
  for (const [name, value] of Object.entries(XHR_STATES)) {
    Object.defineProperty(XMLHttpRequest, name, { value, enumerable: true });
    Object.defineProperty(XMLHttpRequest.prototype, name, { value, enumerable: true });
  }

  // ---- WindowOrWorkerGlobalScope / UniversalGlobalScope operations ----
  const timerHandler = (handler) => (typeof handler === 'function' ? handler : String(handler));
  function setTimeout(handler, timeout = 0, ...args) {
    return N.SetTimer(timerHandler(handler), Number(timeout) || 0, false, ...args);
  }
  function setInterval(handler, timeout = 0, ...args) {
    return N.SetTimer(timerHandler(handler), Number(timeout) || 0, true, ...args);
  }
  function clearTimeout(id = 0) { N.ClearTimer(Number(id) || 0); }
  function clearInterval(id = 0) { N.ClearTimer(Number(id) || 0); }
  function queueMicrotask(callback) {
    if (typeof callback !== 'function') {
      throw new TypeError("Failed to execute 'queueMicrotask' on 'WorkerGlobalScope': The callback provided as parameter 1 is not a function.");
    }
    Promise.resolve().then(() => {
      try {
        callback();
      } catch (error) {
        reportException(error);
      }
    });
  }
  function structuredClone(value, options = undefined) {
    required('WorkerGlobalScope', 'structuredClone', 1, arguments);
    const transfer = options == null ? undefined : options.transfer;
    const list = splitTransfer(transfer === undefined ? [] : Array.from(transfer));
    return withPlatformTransfer(list, () => {
      const result = N.StructuredClone(value, list.ids.length, ...list.ids, ...list.buffers);
      if (result.length > 1) throwDOMException(result);
      neuterPorts(list.ports);
      return result[0];
    });
  }
  function reportError(error) {
    required('WorkerGlobalScope', 'reportError', 1, arguments);
    reportException(error);
  }

  // URL.createObjectURL / revokeObjectURL (url_file_api.cc): the worker's
  // PublicURLManager registers the Blob's data in the shared store.
  defineValue(URL, 'createObjectURL', function createObjectURL(blob) {
    required('URL', 'createObjectURL', 1, arguments);
    const state = blobState.get(blob);
    if (!state) {
      throw new TypeError("Failed to execute 'createObjectURL' on 'URL': parameter 1 is not of type 'Blob'.");
    }
    return N.BlobURLCreate(state.bytes.slice().buffer, state.type);
  }, true);
  defineValue(URL, 'revokeObjectURL', function revokeObjectURL(url) {
    required('URL', 'revokeObjectURL', 1, arguments);
    N.BlobURLRevoke(String(url));
  }, true);

  // ---- structured serialization of the worker's Blob, File and
  // DOMException: V8ScriptValueSerializer::WriteDOMObject /
  // V8ScriptValueDeserializer::ReadDOMObject (bindings/core/v8/
  // serialization), writing the payloads the Window's serializer writes
  // (`webapi::dom_bindings::script_value_serializer`: kBlobTag 'b',
  // kFileTag 'f', kDOMExceptionTag 'x'; fixed-width little-endian fields,
  // UTF-8 strings with their length, the bytes inline), so these objects
  // cross between the worker and its Window in either direction. The
  // realm's `__structuredCloneHooks` is removed by the last bootstrap part. ----
  const registerCloneHooks = global.__structuredCloneHooks;
  if (typeof registerCloneHooks === 'function') {
    const binaryUTF8 = (text) => unescape(encodeURIComponent(text));
    const cloneWriter = (tag) => {
      const parts = [];
      let small = [tag.charCodeAt(0)];
      const flush = () => {
        if (small.length) parts.push(Uint8Array.from(small));
        small = [];
      };
      const uint32 = (value) => {
        const v = value >>> 0;
        small.push(v & 255, (v >>> 8) & 255, (v >>> 16) & 255, v >>> 24);
      };
      const uint64 = (value) => {
        uint32(value % 4294967296);
        uint32(Math.floor(value / 4294967296));
      };
      return {
        uint32,
        uint64,
        double(value) {
          const view = new DataView(new ArrayBuffer(8));
          view.setFloat64(0, value, true);
          for (let index = 0; index < 8; index++) small.push(view.getUint8(index));
        },
        string(text) {
          const bytes = binaryUTF8(String(text));
          uint32(bytes.length);
          for (let index = 0; index < bytes.length; index++) small.push(bytes.charCodeAt(index));
        },
        raw(bytes) {
          uint64(bytes.byteLength);
          flush();
          parts.push(bytes);
        },
        finish() {
          flush();
          let total = 0;
          for (const part of parts) total += part.byteLength;
          const out = new Uint8Array(total);
          let offset = 0;
          for (const part of parts) {
            out.set(part, offset);
            offset += part.byteLength;
          }
          return out;
        },
      };
    };
    const cloneReader = (bytes) => {
      let offset = 0;
      const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
      const need = (count) => {
        if (offset + count > bytes.byteLength) {
          throw new DOMException('Unable to deserialize cloned data.', 'DataCloneError');
        }
      };
      const uint32 = () => {
        need(4);
        const value = view.getUint32(offset, true);
        offset += 4;
        return value;
      };
      const uint64 = () => {
        const low = uint32();
        return uint32() * 4294967296 + low;
      };
      return {
        uint32,
        uint64,
        double() {
          need(8);
          const value = view.getFloat64(offset, true);
          offset += 8;
          return value;
        },
        string() {
          const count = uint32();
          need(count);
          let text = '';
          for (let index = 0; index < count; index++) text += String.fromCharCode(bytes[offset + index]);
          offset += count;
          return decodeURIComponent(escape(text));
        },
        raw() {
          const count = uint64();
          need(count);
          const out = bytes.slice(offset, offset + count);
          offset += count;
          return out;
        },
      };
    };
    // V8ScriptValueSerializer::WriteFile: path, name, relative path, uuid,
    // type, the metadata flag, size, last modified, user visibility; then
    // the bytes.
    const writeFile = (writer, state) => {
      writer.string('');
      writer.string(state.name);
      writer.string('');
      writer.string('');
      writer.string(state.type);
      writer.uint32(1);
      writer.uint64(state.bytes.byteLength);
      writer.double(state.lastModified);
      writer.uint32(0);
      writer.raw(state.bytes);
    };
    const readFile = (reader) => {
      reader.string();
      const name = reader.string();
      reader.string();
      reader.string();
      const type = reader.string();
      reader.uint32();
      reader.uint64();
      const lastModified = reader.double();
      reader.uint32();
      const bytes = reader.raw();
      const file = Object.create(File.prototype);
      blobState.set(file, {
        bytes,
        type: normalizeType(type),
        name,
        lastModified: Number.isFinite(lastModified) ? Math.trunc(lastModified) : Date.now(),
      });
      return file;
    };
    registerCloneHooks((object) => {
      // V8ScriptValueSerializer::WriteDOMObject
      // (v8_script_value_serializer.cc:702-715). The wire index is
      // among the ports only, even with interleaved ArrayBuffers.
      if (portState.has(object)) {
        const index = transferringPorts.indexOf(object);
        if (index < 0) throw new DOMException('A MessagePort could not be cloned because it was not transferred.', 'DataCloneError');
        const writer = cloneWriter('M');
        writer.uint32(index);
        return writer.finish();
      }
      const blob = blobState.get(object);
      if (blob) {
        if (blob.name !== undefined) {
          const writer = cloneWriter('f');
          writeFile(writer, blob);
          return writer.finish();
        }
        const writer = cloneWriter('b');
        writer.string('');
        writer.string(blob.type);
        writer.uint64(blob.bytes.byteLength);
        writer.raw(blob.bytes);
        return writer.finish();
      }
      const exception = domExceptionState.get(object);
      if (exception) {
        const writer = cloneWriter('x');
        writer.string(exception.name);
        writer.string(exception.message);
        writer.string('');
        return writer.finish();
      }
      return undefined;
    }, (tag, bytes, ports) => {
      const reader = cloneReader(bytes);
      switch (String.fromCharCode(tag)) {
        // V8ScriptValueDeserializer::ReadDOMObject
        // (v8_script_value_deserializer.cc:732-740).
        case 'M':
          return ports && ports[reader.uint32()];
        case 'b': {
          reader.string();
          const type = reader.string();
          reader.uint64();
          return createBlob(reader.raw(), type);
        }
        case 'f':
          return readFile(reader);
        case 'x': {
          const name = reader.string();
          const message = reader.string();
          reader.string();
          return new DOMException(message, name);
        }
        default:
          return undefined;
      }
    }, 'bfxM', Blob.prototype, DOMException.prototype, MessagePort.prototype);
  }

  // The bootstrap parts (`worker_parts::SOURCES`, evaluated after this
  // script in the same realm: streams, FileReader, BroadcastChannel,
  // EventSource, WebSocket, the scheduler, Web Locks, Permissions and
  // StorageManager) take this script's shared helpers from
  // `__workerInternals`; the last part removes it before any worker script
  // runs. Each part captures and deletes its own `__worker*` natives.
  defineValue(global, '__workerInternals', Object.freeze({
    global, defineValue, exposeGlobal, illegalConstructor, required, throwDOMException,
    DOMException, Event, EventTarget, MessageEvent, ErrorEvent, ProgressEvent, st, dispatch,
    defineEventHandler, reportException, blobState, blobOf, createBlob, File, Blob,
    TextEncoder, TextDecoder, N, info, AbortSignal, AbortController, signalState,
    createDependentSignal, WorkerGlobalScope, WorkerNavigator, DedicatedWorkerGlobalScope,
    platformTransferables, bodyStreams,
  }));
  // The [Global] interfaces and their members.
  for (const [name, value] of Object.entries({
    EventTarget, Event, MessageEvent, ErrorEvent, PromiseRejectionEvent, ProgressEvent, DOMException,
    WorkerGlobalScope, DedicatedWorkerGlobalScope, WorkerLocation, WorkerNavigator,
    URL, URLSearchParams, TextEncoder, TextDecoder, Crypto, Performance, Headers, Request, Response,
    MessageChannel, MessagePort, AbortController, AbortSignal, Blob, File,
    XMLHttpRequestEventTarget, XMLHttpRequestUpload, XMLHttpRequest,
  })) {
    exposeGlobal(name, value);
  }
  for (const [name, value] of Object.entries({
    setTimeout, setInterval, clearTimeout, clearInterval, queueMicrotask, structuredClone,
    reportError, atob, btoa, fetch,
  })) {
    defineValue(global, name, value, true);
  }
  defineValue(global, 'crypto', crypto, true);
  defineValue(global, 'performance', performance, true);
  defineValue(global, 'name', info.name, true);
  defineValue(global, 'origin', info.origin, true);
  defineValue(global, 'isSecureContext', info.secure, true);
  try {
    Object.setPrototypeOf(global, DedicatedWorkerGlobalScope.prototype);
  } catch (_) {
    // A global whose [[Prototype]] is fixed gets the members as its own
    // properties ([Global] interfaces place them on the global object).
    for (const prototype of [EventTarget.prototype, WorkerGlobalScope.prototype, DedicatedWorkerGlobalScope.prototype]) {
      for (const key of Reflect.ownKeys(prototype)) {
        if (key !== 'constructor') {
          Object.defineProperty(global, key, Object.getOwnPropertyDescriptor(prototype, key));
        }
      }
    }
  }

  // The worker loop's entry points (WorkerGlobalScope::ReceiveMessage and
  // the realm's error reporting).
  // The ports transferred with a message arrive as native port ids, each
  // entangled with a new MessagePort (MessagePort::EntanglePorts).
  N.Register('createport', createPort);
  N.Register('message', (data, ...ports) => {
    const event = new MessageEvent('message', { data, ports });
    st(event).trusted = true;
    dispatch(global, event);
  });
  // MessagePort::DispatchMessageEvent at a started port of this scope.
  N.Register('portmessage', (id, data, ...ports) => {
    const port = livePorts.get(id);
    if (!port) return;
    const event = new MessageEvent('message', { data, ports });
    st(event).trusted = true;
    dispatch(port, event);
  });
  N.Register('portmessageerror', (id) => {
    const port = livePorts.get(id);
    if (!port) return;
    const event = new MessageEvent('messageerror');
    st(event).trusted = true;
    dispatch(port, event);
  });
  N.Register('messageerror', () => {
    const event = new MessageEvent('messageerror');
    st(event).trusted = true;
    dispatch(global, event);
  });
  N.Register('error', (message, filename, lineno, colno) =>
    reportErrorRecord(uncaught(message), filename, lineno, colno, null, false));
})();
