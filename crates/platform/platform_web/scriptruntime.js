// Experimental VM adapter for trusted documents. Runs on the document's
// existing Wasm Worker. The scope below implements Window name lookup, not
// isolation from Worker capabilities. Never enable it for untrusted pages.
export function scriptImports(memory, instance) {
  if (!WebAssembly.Suspending || !WebAssembly.promising) {
    throw new Error('--host-script requires WebAssembly JS Promise Integration (JSPI)');
  }
  const decoder = new TextDecoder();
  const realms = new Map();
  const values = new Map();
  const objects = new WeakMap();
  const proxies = new WeakSet();
  const unhandled = Symbol('unhandled');
  const stack = [];
  let next = 1;
  let needsCheckpoint = false;
  let channel;
  // WASI threads normally never return to the Worker event loop. Yield
  // until the next task so native Promise reactions (including async/await
  // chains) and queued Rechrom callbacks drain in the same microtask queue.
  const checkpoint = new WebAssembly.Suspending(() => {
    needsCheckpoint = false;
    channel ??= new MessageChannel();
    return new Promise(resolve => {
      channel.port1.onmessage = () => {
        channel.port1.onmessage = null;
        needsCheckpoint = false;
        resolve();
      };
      channel.port2.postMessage(null);
    });
  });
  function hold(value) {
    if (value === undefined) return 0;
    if (next > 0x7fffffff) throw new RangeError('JS handle space exhausted');
    const id = next++;
    values.set(id, value);
    return id;
  }
  function take(id) {
    const value = values.get(id);
    values.delete(id);
    return value;
  }
  function callback(realm, index, name, length) {
    const f = function (...args) {
      stack.push([this, ...args]);
      try {
        const id = instance().rechrom_script_dispatch(realm, index, args.length + 1);
        if (id < 0) throw take(-id);
        return take(id);
      } finally {
        stack.pop();
      }
    };
    Object.defineProperties(f, { name: { value: name }, length: { value: length } });
    return f;
  }

  function wrapper(key, id, property, query, enumerate, override, enumerable) {
    const target = {};
    if (query) {
      objects.set(target, { key, id: BigInt(id) });
      return named(target, Object.prototype, true, 0, property, null, query, null,
                   enumerate, { override, enumerable });
    }
    const value = property ? new Proxy(target, {
      get(target, key, receiver) {
        if (typeof key === 'string' && !Object.hasOwn(target, key)) {
          const answer = property(key);
          if (answer !== unhandled) return answer;
        }
        return Reflect.get(target, key, receiver);
      },
      set(target, key, value, receiver) {
        if (typeof key === 'string' && !Object.hasOwn(target, key)) {
          const answer = property(key, value);
          if (answer !== unhandled) return true;
        }
        return Reflect.set(target, key, value, receiver);
      },
    }) : target;
    objects.set(value, { key, id: BigInt(id) });
    if (property) proxies.add(value);
    return value;
  }

  function named(holder, prototype, replace, conversion, get, set, query, remove, enumerate, indexed) {
    const target = Object.create(prototype);
    const visible = key => typeof key === 'string' &&
      (indexed?.override ? !Object.hasOwn(target, key) : !Reflect.has(target, key));
    const isIndex = key => String(key >>> 0) === key && key !== '4294967295';
    const proxy = new Proxy(target, {
      get(obj, key, receiver) {
        if (get && visible(key)) {
          const value = get(key);
          if (value !== unhandled) return value;
        }
        return Reflect.get(obj, key, receiver);
      },
      set(obj, key, value, receiver) {
        if (typeof key === 'string' && set && !Reflect.has(obj, key)) {
          if (conversion === 2 && value === null) value = '';
          if (conversion === 2 && Object(value) === value && query?.(key) !== true) {
            return Reflect.set(obj, key, value, receiver);
          }
          if (set(key, conversion ? `${value}` : value) !== unhandled) return true;
        }
        return Reflect.set(obj, key, value, receiver);
      },
      has: (obj, key) => Reflect.has(obj, key) || (typeof key === 'string' && query?.(key) === true),
      deleteProperty(obj, key) {
        if (indexed && visible(key) && query(key) === true) {
          return !!indexed.override && !isIndex(key);
        }
        const answer = typeof key === 'string' && remove ? remove(key) : unhandled;
        return answer === unhandled ? Reflect.deleteProperty(obj, key) : answer !== false;
      },
      ownKeys(obj) {
        const extra = enumerate?.();
        return [...new Set([...Reflect.ownKeys(obj), ...(Array.isArray(extra) ? extra : [])])];
      },
      getOwnPropertyDescriptor(obj, key) {
        const own = Reflect.getOwnPropertyDescriptor(obj, key);
        if (own || !visible(key) || query?.(key) !== true) return own;
        const enumerable = indexed ? !!indexed.enumerable || isIndex(key) : !!enumerate;
        return { value: get(key), writable: !!set, enumerable, configurable: true };
      },
    });
    proxies.add(proxy);
    if (replace && objects.has(holder)) objects.set(proxy, objects.get(holder));
    return proxy;
  }

  function init(realm, key) {
    const window = {};
    // WebIDL installs its own globals and prototypes onto this Window. Share
    // ECMAScript intrinsics only. No DOM operations are forwarded to Chrome.
    const names = ('Object Function Array Number parseFloat parseInt Infinity NaN undefined Boolean String Symbol Date ' +
      'Promise RegExp Error AggregateError EvalError RangeError ReferenceError SyntaxError TypeError URIError ' +
      'ArrayBuffer SharedArrayBuffer DataView Uint8Array Int8Array Uint16Array Int16Array Uint32Array Int32Array ' +
      'Float16Array Float32Array Float64Array Uint8ClampedArray BigUint64Array BigInt64Array BigInt Map Set WeakMap ' +
      'WeakSet WeakRef FinalizationRegistry Proxy Reflect JSON Math Intl Atomics WebAssembly isFinite isNaN eval ' +
      'decodeURI decodeURIComponent encodeURI encodeURIComponent escape unescape').split(' ');
    for (const name of names) {
      const desc = Object.getOwnPropertyDescriptor(globalThis, name);
      if (desc) Object.defineProperty(window, name, desc);
    }
    Object.defineProperty(window, 'globalThis', { value: window, configurable: true, writable: true });
    objects.set(window, { key, id: 0n });
    realms.set(realm, window);
  }

  // Direct eval normally discards its bindings on return. Carry a closure
  // created *in* the preceding script's environment to the next script in
  // this Window. A final var statement has empty completion, preserving the
  // result of expressions (including WebIDL factories). No source parsing.
  // This approximates a global environment, not a separate ECMAScript realm.
  const scopes = new WeakMap();
  const entry = 'function(__rcJob) { return eval(__rcJob.take()); }';
  const createScope = Function('scope', `with (scope) { return ${entry}; }`);
  const saveScope = `\n;var __rcCompletion = __rcJob.save(${entry});`;
  function evaluate(win, source, name) {
    const run = scopes.get(win) || createScope(win);
    const url = name ? '\n//# sourceURL=' + name.replace(/[\r\n\u2028\u2029]/g, '') : '';
    return run.call(win, {
      take() {
        const text = source + saveScope + url;
        source = null;
        return text;
      },
      save(next) { scopes.set(win, next); },
    });
  }
  function op(realm, name, args) {
    const win = realms.get(realm);
    const [a, b, c] = args;
    if (['evaluate', 'call', 'construct', 'then', 'enqueue', 'resolve'].includes(name)) {
      needsCheckpoint = true;
    }
    switch (name) {
      case 'init': return init(realm, a);
      case 'dispose': realms.delete(realm); return;
      case 'global': return win;
      case 'globalPrototype': return Object.getPrototypeOf(win);
      case 'install':
        Object.assign(win, { __idlInstall: a, __idlRegister: b, __idlMember: c });
        return;
      case 'callback': return callback(realm, a, b, c);
      case 'define':
        Object.defineProperty(win, a, { value: b, writable: true, configurable: true, enumerable: true });
        return;
      case 'accessor':
        Object.defineProperty(win, a, {
          get() { const v = b(); return v === unhandled ? undefined : v; },
          set(value) { c(value); }, configurable: true, enumerable: true,
        });
        return;
      case 'evaluate': return evaluate(win, a, b);
      case 'enqueue':
        queueMicrotask(() => { if (realms.has(realm)) a(); });
        return;
      case 'call': return Reflect.apply(a, b, args.slice(2));
      case 'get': return a[b];
      case 'set': a[b] = c; return;
      case 'null': return null;
      case 'true': return true;
      case 'false': return false;
      case 'unhandled': return unhandled;
      case 'tag': objects.set(a, { key: b, id: BigInt(c) }); return;
      case 'wrapper': return wrapper(...args);
      case 'named': return named(...args);
      case 'prototype':
        if (Object.getPrototypeOf(a) === Object.prototype) Object.setPrototypeOf(a, b);
        return;
      case 'setPrototype': return Reflect.setPrototypeOf(a, b);
      case 'array': return args;
      case 'record': {
        const record = {};
        for (let i = 0; i < args.length; i += 2) {
          Object.defineProperty(record, args[i], { value: args[i + 1], enumerable: true, writable: true, configurable: true });
        }
        return record;
      }
      case 'frozen': return Object.freeze(args);
      case 'error': return new ([SyntaxError, TypeError, RangeError, Error][a])(b);
      case 'diagnostic': return String(a?.stack || a);
      case 'capability': return Promise.withResolvers();
      case 'resolve': return Promise.resolve(a);
      case 'then': return Promise.prototype.then.call(a, b, c);
      case 'handled': Promise.prototype.catch.call(a, () => {}); return;
      case 'constructor':
        try { Reflect.construct(Object, [], a); return true; } catch { return false; }
      case 'construct': return Reflect.construct(a, args.slice(2), b || a);
      case 'proxy': return proxies.has(a);
      case 'boolean': return !!a;
      case 'iterator': return Symbol.iterator;
      case 'iterate': return Array.from({ [Symbol.iterator]: () => Reflect.apply(b, a, []) });
      case 'keys': return Object.keys(a);
      case 'clone': return structuredClone(a);
      case 'typed': return new globalThis[a](b);
      case 'typedName': return ArrayBuffer.isView(a) ? a.constructor.name : '';
      case 'byteLength': return a.byteLength;
      case 'write': new Uint8Array(a.buffer, a.byteOffset, a.byteLength).set(new Uint8Array(b)); return;
      case 'toString': return `${a}`;
      case 'int32': return a | 0;
      case 'number': return +a;
      default: throw new TypeError('unknown script operation ' + name);
    }
  }

  return {
    // V8 wasm-wrappers-inl.h:465-492 checks for JS frames before
    // invoking a suspending import. Check in a regular import so a nested
    // dispatch leaves any pending jobs for the outermost checkpoint.
    checkpoint_pending() { return stack.length === 0 && needsCheckpoint; },
    checkpoint,
    run(realm, name, len, ptr, count) {
      // Copy the handle list before calling JS. User code can re-enter
      // Wasm, allocate, or grow the shared memory.
      try {
        const key = decoder.decode(new Uint8Array(memory.buffer, name, len).slice());
        const args = Array.from(new Int32Array(memory.buffer, ptr, count), id => values.get(id));
        return hold(op(realm, key, args));
      } catch (error) {
        return -hold(error === undefined ? new Error('uncaught undefined') : error);
      }
    },
    argument(i) { return hold(stack.at(-1)[i]); },
    retain(id) { return hold(values.get(id)); },
    release(id) { values.delete(id); },
    number: hold,
    string(ptr, len) {
      const units = new Uint16Array(memory.buffer, ptr, len);
      let value = '';
      for (let i = 0; i < len; i += 8192) value += String.fromCharCode(...units.subarray(i, i + 8192));
      return hold(value);
    },
    bytes(ptr, len) { return hold(new Uint8Array(memory.buffer, ptr, len).slice().buffer); },
    kind(id) {
      const v = values.get(id);
      if (v === undefined) return 0;
      if (v === null) return 1;
      switch (typeof v) {
        case 'boolean': return 2;
        case 'number': return 3;
        case 'string': return 4;
        case 'function': return 5;
        case 'object': return v instanceof ArrayBuffer ? 7 : ArrayBuffer.isView(v) ? 8 : 6;
        default: return 9;
      }
    },
    as_number(id) {
      const v = values.get(id);
      return typeof v === 'number' || typeof v === 'boolean' ? Number(v) : NaN;
    },
    copy_units(id, ptr) {
      const value = values.get(id);
      if (typeof value !== 'string') return 0;
      if (ptr) {
        const dest = new Uint16Array(memory.buffer, ptr, value.length);
        for (let i = 0; i < value.length; i++) dest[i] = value.charCodeAt(i);
      }
      return value.length;
    },
    copy_bytes(id, ptr, capacity) {
      const value = values.get(id);
      const source = ArrayBuffer.isView(value) ? new Uint8Array(value.buffer, value.byteOffset, value.byteLength) : new Uint8Array(value);
      if (ptr && source.length <= capacity) new Uint8Array(memory.buffer, ptr, capacity).set(source);
      return source.length;
    },
    namespace: id => objects.get(values.get(id))?.key || 0,
    object_id: id => objects.get(values.get(id)).id,
    same: (a, b) => values.get(a) === values.get(b),
  };
}
