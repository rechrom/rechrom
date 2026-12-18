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
// fetch's transport, URL parsing, UTF-8, random bytes, exception locations)
// stay native.
(() => {
  'use strict';
  const global = globalThis;
  const N = {};
  for (const name of [
    'PostMessage', 'Close', 'ImportScripts', 'SetTimer', 'ClearTimer', 'StructuredClone',
    'Fetch', 'ExceptionInfo', 'ForwardError', 'Register', 'ScopeInfo', 'LocationHref', 'Now',
    'ParseURL', 'SetURL', 'EncodeUTF8', 'DecodeUTF8', 'RandomBytes',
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
  class DOMException extends Error {
    constructor(message = '', name = 'Error') {
      super(String(message));
      defineValue(this, 'name', String(name));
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
  function defineEventHandler(prototype, name, onError = false) {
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
    postMessage(message, transfer = undefined) {
      required('DedicatedWorkerGlobalScope', 'postMessage', 1, arguments);
      throwDOMException(N.PostMessage(message, ...transferList(transfer)));
    }
    close() { N.Close(); }
  }
  for (const name of ['onmessage', 'onmessageerror']) {
    defineEventHandler(DedicatedWorkerGlobalScope.prototype, name);
  }
  function transferList(transfer) {
    if (transfer === undefined || transfer === null) return [];
    const list = typeof transfer === 'object' && !(Symbol.iterator in transfer)
      ? (transfer.transfer === undefined ? [] : Array.from(transfer.transfer))
      : Array.from(transfer);
    list.forEach((item, index) => {
      if (!(item instanceof ArrayBuffer)) {
        throw new DOMException(`Value at index ${index} does not have a transferable type.`, 'DataCloneError');
      }
    });
    return list;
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

  // ---- modules/encoding (UTF-8 only) ----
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
  class TextDecoder {
    constructor(label = 'utf-8', options = undefined) {
      const name = String(label).trim().toLowerCase();
      if (!['utf-8', 'utf8', 'unicode-1-1-utf-8', 'unicode11utf8', 'unicode20utf8', 'x-unicode20utf8'].includes(name)) {
        throw new RangeError(`Failed to construct 'TextDecoder': The encoding label provided ('${label}') is invalid.`);
      }
      decoderState.set(this, {
        fatal: !!(options && options.fatal),
        ignoreBOM: !!(options && options.ignoreBOM),
      });
    }
    get encoding() { return 'utf-8'; }
    get fatal() { return decoderState.get(this).fatal; }
    get ignoreBOM() { return decoderState.get(this).ignoreBOM; }
    decode(input = undefined, options = undefined) {
      if (input === undefined || input === null) return '';
      const state = decoderState.get(this);
      const result = N.DecodeUTF8(bufferOf(input, 'TextDecoder', 'decode'), state.ignoreBOM, state.fatal);
      if (result === null) {
        throw new TypeError("Failed to execute 'decode' on 'TextDecoder': The encoded data was not valid.");
      }
      return result;
    }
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
      new Uint8Array(array.buffer, array.byteOffset, array.byteLength).set(new Uint8Array(N.RandomBytes(array.byteLength)));
      return array;
    }
    randomUUID() {
      const bytes = new Uint8Array(N.RandomBytes(16));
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
  const extractBody = (body, headers) => {
    if (body === undefined || body === null) return null;
    if (body instanceof ArrayBuffer) return body.slice(0);
    if (ArrayBuffer.isView(body)) return body.buffer.slice(body.byteOffset, body.byteOffset + body.byteLength);
    if (body instanceof URLSearchParams) {
      if (!headers.has('content-type')) headers.set('content-type', 'application/x-www-form-urlencoded;charset=UTF-8');
      return N.EncodeUTF8(body.toString());
    }
    if (!headers.has('content-type')) headers.set('content-type', 'text/plain;charset=UTF-8');
    return N.EncodeUTF8(String(body));
  };
  const consume = (object) => {
    const state = bodyState.get(object);
    if (!state) return Promise.reject(new TypeError('Illegal invocation'));
    if (state.used) return Promise.reject(new TypeError('body stream already read'));
    state.used = true;
    return Promise.resolve(state.body === null ? new ArrayBuffer(0) : state.body.slice(0));
  };
  const Body = {
    get bodyUsed() { return bodyState.get(this).used; },
    arrayBuffer() { return consume(this); },
    text() { return consume(this).then((buffer) => N.DecodeUTF8(buffer, false, false)); },
    json() { return this.text().then((text) => JSON.parse(text)); },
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
      if (options.body !== undefined) {
        if (method === 'GET' || method === 'HEAD') {
          throw new TypeError("Failed to construct 'Request': Request with GET/HEAD method cannot have body.");
        }
        body = extractBody(options.body, headers);
      }
      defineValue(this, 'url', url, true);
      defineValue(this, 'method', method, true);
      defineValue(this, 'headers', headers, true);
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
    get redirected() { return false; }
    get type() { return bodyState.get(this).type; }
    clone() {
      const state = bodyState.get(this);
      const copy = Object.create(Response.prototype);
      bodyState.set(copy, { ...state, headers: new Headers(state.headers), body: state.body === null ? null : state.body.slice(0) });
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
  function fetch(input, init = undefined) {
    try {
      const request = new Request(input, init);
      const flat = [];
      for (const [name, value] of request.headers) flat.push(name, value);
      const body = bodyState.get(request).body;
      return N.Fetch(request.url, request.method, body === null ? undefined : body, ...flat).then((result) => {
        const response = Object.create(Response.prototype);
        const headers = new Headers();
        for (let index = 0; index + 1 < result[3].length; index += 2) headers.append(result[3][index], result[3][index + 1]);
        bodyState.set(response, {
          body: result[4], used: false, status: result[0], statusText: result[1], url: result[2], headers, type: 'basic',
        });
        return response;
      });
    } catch (error) {
      return Promise.reject(error);
    }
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
    const result = N.StructuredClone(value, ...transferList(options));
    if (result.length > 1) throw new DOMException(result[2], result[1]);
    return result[0];
  }
  function reportError(error) {
    required('WorkerGlobalScope', 'reportError', 1, arguments);
    reportException(error);
  }

  // The [Global] interfaces and their members.
  for (const [name, value] of Object.entries({
    EventTarget, Event, MessageEvent, ErrorEvent, PromiseRejectionEvent, DOMException,
    WorkerGlobalScope, DedicatedWorkerGlobalScope, WorkerLocation, WorkerNavigator,
    URL, URLSearchParams, TextEncoder, TextDecoder, Crypto, Performance, Headers, Request, Response,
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
  N.Register('message', (data) => {
    const event = new MessageEvent('message', { data });
    st(event).trusted = true;
    dispatch(global, event);
  });
  N.Register('messageerror', () => {
    const event = new MessageEvent('messageerror');
    st(event).trusted = true;
    dispatch(global, event);
  });
  N.Register('error', (message, filename, lineno, colno) =>
    reportErrorRecord(uncaught(message), filename, lineno, colno, null, false));
})();
