// The WebAssembly namespace (WebAssembly JS API; V8 v8/src/wasm/wasm-js.cc
// WasmJs::Install and its Web*Impl callbacks, with Blink's
// bindings/core/v8/v8_wasm_response_extensions.cc for the streaming
// methods). The interface objects, argument checks and messages are here;
// compilation, instantiation, values and memory buffers are the native
// half (`wasm.rs`) reached through `native`. Runs once per realm, on the
// first read of the lazy `WebAssembly` property, over the realm's globals
// as they are then.
(native => {
  'use strict';
  const global = globalThis;
  const {create, defineProperty, freeze, setPrototypeOf} = Object;
  const ReflectConstruct = Reflect.construct;
  const ArrayBufferCtor = ArrayBuffer;
  const isView = ArrayBuffer.isView;
  const Uint8ArrayCtor = Uint8Array;
  const SharedArrayBufferCtor = typeof SharedArrayBuffer === 'function' ? SharedArrayBuffer : undefined;
  const WeakMapCtor = WeakMap;
  const MapCtor = Map;
  const PromiseCtor = Promise;
  const TypeErrorCtor = TypeError;
  const RangeErrorCtor = RangeError;
  const StringCtor = String;
  const NumberCtor = Number;
  const MathTrunc = Math.trunc;
  const BigIntAsIntN = BigInt.asIntN;

  const hidden = (object, name, value) =>
    defineProperty(object, name, {value, writable: true, enumerable: false, configurable: true});
  const tag = (object, name) =>
    defineProperty(object, Symbol.toStringTag, {value: name, writable: false, enumerable: false, configurable: true});

  // wasm-js.cc WasmJs::InstallError: CompileError, LinkError and
  // RuntimeError are NativeError-like constructors whose prototype
  // inherits from Error.prototype.
  const makeError = name => {
    const constructor = {[name]: function(message, options) {
      return ReflectConstruct(global.Error, arguments, new.target || constructor);
    }}[name];
    const prototype = create(global.Error.prototype);
    hidden(prototype, 'constructor', constructor);
    hidden(prototype, 'name', name);
    hidden(prototype, 'message', '');
    defineProperty(constructor, 'prototype', {value: prototype, writable: false, enumerable: false, configurable: false});
    setPrototypeOf(constructor, global.Error);
    return constructor;
  };
  const CompileError = makeError('CompileError');
  const LinkError = makeError('LinkError');
  const RuntimeError = makeError('RuntimeError');
  native.setIntrinsics(CompileError, LinkError, RuntimeError, value => {
    if (value === null || (typeof value !== 'object' && typeof value !== 'function'))
      throw new TypeErrorCtor('multi-return value must be iterable');
    return [...value];
  });

  // Private records (the internal slots).
  const modules = new WeakMapCtor();   // Module -> module handle
  const instances = new WeakMapCtor(); // Instance -> exports object
  const memories = new WeakMapCtor();  // Memory -> memory handle
  const tables = new WeakMapCtor();    // Table -> table handle
  const globals = new WeakMapCtor();   // Global -> global handle
  // One object per engine object (the JS API's object caches).
  const memoryObjects = new MapCtor();
  const tableObjects = new MapCtor();
  const globalObjects = new MapCtor();

  const isObject = value => value !== null && (typeof value === 'object' || typeof value === 'function');

  // The bytes of a BufferSource, viewed (wasm-js.cc GetFirstArgumentAsBytes).
  const viewOf = (source, api, message) => {
    if (source instanceof ArrayBufferCtor || (SharedArrayBufferCtor && source instanceof SharedArrayBufferCtor))
      return new Uint8ArrayCtor(source);
    if (isView(source))
      return new Uint8ArrayCtor(source.buffer, source.byteOffset, source.byteLength);
    throw new TypeErrorCtor(`${api}: ${message || 'Argument 0 must be a buffer source'}`);
  };
  // A copy taken when the call starts (the spec's "get a copy of the
  // buffer source"), for work that finishes later.
  const copyOf = (source, api, message) => viewOf(source, api, message).slice();

  const compileOrThrow = (bytes, api) => {
    const result = native.compile(bytes);
    if (typeof result === 'string') throw new CompileError(`${api}: ${result}`);
    return result;
  };
  const newModule = handle => {
    const module = create(Module.prototype);
    modules.set(module, handle);
    return module;
  };
  const moduleHandle = (module, api) => {
    const handle = modules.get(module);
    if (handle === undefined) throw new TypeErrorCtor(`${api}: Argument 0 must be a WebAssembly.Module`);
    return handle;
  };

  const memoryObject = handle => {
    let memory = memoryObjects.get(handle);
    if (memory === undefined) {
      memory = create(Memory.prototype);
      memories.set(memory, handle);
      memoryObjects.set(handle, memory);
    }
    return memory;
  };
  const tableObject = handle => {
    let table = tableObjects.get(handle);
    if (table === undefined) {
      table = create(Table.prototype);
      tables.set(table, handle);
      tableObjects.set(handle, table);
    }
    return table;
  };
  const globalObject = handle => {
    let object = globalObjects.get(handle);
    if (object === undefined) {
      object = create(Global.prototype);
      globals.set(object, handle);
      globalObjects.set(handle, object);
    }
    return object;
  };

  // "read the imports" (JS API 3.2 / wasm-js.cc ImportObject checks in
  // module-instantiate.cc InstanceBuilder::ProcessImports).
  const readImports = (handle, importObject, api) => {
    const imports = native.imports(handle);
    if (imports.length > 0 && importObject === undefined)
      throw new TypeErrorCtor(`${api}: Imports argument must be present and must be an object`);
    const resolved = [];
    for (let index = 0; index < imports.length; index++) {
      const entry = imports[index];
      const moduleName = entry[0], name = entry[1], kind = entry[2];
      const namespace = importObject[moduleName];
      if (!isObject(namespace))
        throw new TypeErrorCtor(`${api}: Import #${index} "${moduleName}": module is not an object or function`);
      const value = namespace[name];
      const fail = what => new LinkError(`${api}: Import #${index} "${moduleName}" "${name}": ${what}`);
      if (kind === 'function') {
        if (typeof value !== 'function') throw fail('function import requires a callable');
        resolved[index] = [1, value];
      } else if (kind === 'memory') {
        const memory = memories.get(value);
        if (memory === undefined) throw fail('memory import must be a WebAssembly.Memory object');
        resolved[index] = [0, memory];
      } else if (kind === 'table') {
        const table = tables.get(value);
        if (table === undefined) throw fail('table import requires a WebAssembly.Table');
        resolved[index] = [0, table];
      } else if (kind === 'global') {
        const object = globals.get(value);
        if (object !== undefined) {
          resolved[index] = [0, object];
        } else {
          const type = entry[3], mutable = entry[4];
          if (type === 'i64' && typeof value !== 'bigint')
            throw fail('global import must be a BigInt value');
          if ((type === 'i32' || type === 'f32' || type === 'f64') && typeof value !== 'number')
            throw fail('global import must be a number, valid Wasm reference, or WebAssembly.Global object');
          if (type === 'v128')
            throw fail('global import must be a number, valid Wasm reference, or WebAssembly.Global object');
          if (mutable) throw fail('imported mutable global must be a WebAssembly.Global object');
          resolved[index] = [1, value];
        }
      } else {
        throw fail(`unsupported import kind '${kind}'`);
      }
    }
    return resolved;
  };

  // Instantiates and builds the frozen, null-prototype exports object
  // (JS API "initialize an instance object"; module-instantiate.cc
  // ProcessExports).
  const instantiate = (handle, importObject, api) => {
    if (importObject !== undefined && !isObject(importObject))
      throw new TypeErrorCtor(`${api}: Argument 1 must be an object`);
    const instanceHandle = native.instantiate(handle, readImports(handle, importObject, api), api);
    const exportsObject = create(null);
    const exported = native.instanceExports(instanceHandle);
    for (let index = 0; index < exported.length; index++) {
      const entry = exported[index];
      const kind = entry[1];
      const value = kind === 'function' ? entry[2]
        : kind === 'memory' ? memoryObject(entry[2])
        : kind === 'table' ? tableObject(entry[2])
        : globalObject(entry[2]);
      defineProperty(exportsObject, entry[0], {value, writable: true, enumerable: true, configurable: true});
    }
    freeze(exportsObject);
    return exportsObject;
  };
  const newInstance = (module, importObject, api) => {
    const exportsObject = instantiate(moduleHandle(module, api), importObject, api);
    const instance = create(Instance.prototype);
    instances.set(instance, exportsObject);
    return instance;
  };

  // [EnforceRange] unsigned long (WebIDL 3.2.4.9), with wasm-js.cc's
  // EnforceUint32 messages.
  const enforceRange = (value, api, what) => {
    const number = NumberCtor(value);
    if (number !== number || number === Infinity || number === -Infinity)
      throw new TypeErrorCtor(`${api}: ${what} must be convertible to a number`);
    const integer = MathTrunc(number);
    if (integer < 0 || integer > 0xFFFFFFFF)
      throw new TypeErrorCtor(`${api}: ${what} must be in the unsigned long range`);
    return integer;
  };
  const descriptorProperty = (descriptor, name, api, upper, required, is64) => {
    const value = descriptor[name];
    if (value === undefined) {
      if (required) throw new TypeErrorCtor(`${api}: Property '${name}' is required`);
      return undefined;
    }
    const integer = enforceAddress(value, is64, api, `Property '${name}'`);
    if (integer > upper)
      throw new RangeErrorCtor(`${api}: Property '${name}': value ${integer} is above the upper bound ${upper}`);
    return integer;
  };
  // memory64 JS API: the descriptor's `address` ('i32' or 'i64';
  // wasm-js.cc GetAddressType). Returns whether it is i64.
  const addressIs64 = (descriptor, api) => {
    const value = descriptor.address;
    if (value === undefined) return false;
    const name = StringCtor(value);
    if (name === 'i32') return false;
    if (name === 'i64') return true;
    throw new TypeErrorCtor(`${api}: Descriptor property 'address' must be 'i32' or 'i64'`);
  };
  // [EnforceRange] unsigned long long over ToBigInt, for an i64 address
  // type's AddressValue (wasm-js.cc EnforceBigIntRange / AddressValueToU64).
  const enforceBigIntRange = (value, api, what) => {
    let big;
    if (typeof value === 'bigint') big = value;
    else if (typeof value === 'number')
      throw new TypeErrorCtor(`${api}: ${what} must be convertible to a BigInt`);
    // ToBigInt for strings, booleans and objects (asIntN applies ToBigInt;
    // the width keeps every in-range value).
    else big = BigIntAsIntN(128, value);
    if (big < 0n || big > 0xFFFFFFFFFFFFFFFFn)
      throw new TypeErrorCtor(`${api}: ${what} must be in u64 range`);
    return big;
  };
  const enforceAddress = (value, is64, api, what) =>
    is64 ? enforceBigIntRange(value, api, what) : enforceRange(value, api, what);
  const referenceType = (value, api, property) => {
    const name = StringCtor(value);
    if (name === 'anyfunc' || name === 'funcref') return 'funcref';
    if (name === 'externref') return 'externref';
    throw new TypeErrorCtor(`${api}: Descriptor property '${property}' must be a WebAssembly reference type`);
  };

  // kV8MaxWasmMemory32Pages, kV8MaxWasmMemory64Pages (16 GiB on 64-bit
  // hosts) and kV8MaxWasmTableInitEntries (wasm-limits.h).
  const MAX_MEMORY_PAGES = 65536;
  const MAX_MEMORY64_PAGES = 262144;
  const MAX_TABLE_SIZE = 10000000;

  class Module {
    constructor(bytes) {
      const api = 'WebAssembly.Module()';
      modules.set(this, compileOrThrow(viewOf(bytes, api), api));
    }
    static exports(module) {
      const exported = native.exports(moduleHandle(module, 'WebAssembly.Module.exports()'));
      const result = [];
      for (let index = 0; index < exported.length; index++)
        result[index] = {name: exported[index][0], kind: exported[index][1]};
      return result;
    }
    static imports(module) {
      const imported = native.imports(moduleHandle(module, 'WebAssembly.Module.imports()'));
      const result = [];
      for (let index = 0; index < imported.length; index++)
        result[index] = {module: imported[index][0], name: imported[index][1], kind: imported[index][2]};
      return result;
    }
    static customSections(module, sectionName) {
      const api = 'WebAssembly.Module.customSections()';
      const handle = moduleHandle(module, api);
      if (sectionName === undefined) throw new TypeErrorCtor(`${api}: Argument 1 is required`);
      return native.customSections(handle, StringCtor(sectionName));
    }
  }
  tag(Module.prototype, 'WebAssembly.Module');

  class Instance {
    constructor(module) {
      const importObject = arguments[1];
      const api = 'WebAssembly.Instance()';
      instances.set(this, instantiate(moduleHandle(module, api), importObject, api));
    }
    get exports() {
      const exportsObject = instances.get(this);
      if (exportsObject === undefined) throw new TypeErrorCtor('Receiver is not a WebAssembly.Instance');
      return exportsObject;
    }
  }
  tag(Instance.prototype, 'WebAssembly.Instance');

  const memoryHandle = (memory, api) => {
    const handle = memories.get(memory);
    if (handle === undefined) throw new TypeErrorCtor(`${api}: Receiver is not a WebAssembly.Memory`);
    return handle;
  };
  class Memory {
    constructor(descriptor) {
      const api = 'WebAssembly.Memory()';
      if (!isObject(descriptor)) throw new TypeErrorCtor(`${api}: Argument 0 must be a memory descriptor`);
      const is64 = addressIs64(descriptor, api);
      const upper = is64 ? MAX_MEMORY64_PAGES : MAX_MEMORY_PAGES;
      const initial = descriptorProperty(descriptor, 'initial', api, upper, true, is64);
      const maximum = descriptorProperty(descriptor, 'maximum', api, upper, false, is64);
      if (maximum !== undefined && maximum < initial)
        throw new RangeErrorCtor(`${api}: Property 'maximum': value ${maximum} is below the lower bound ${initial}`);
      if (descriptor.shared) {
        if (maximum === undefined)
          throw new TypeErrorCtor(`${api}: If shared is true, maximum property should be defined.`);
        // Shared memories need the threads proposal, which the engine does
        // not run.
        throw new TypeErrorCtor(`${api}: shared WebAssembly.Memory is not supported`);
      }
      const handle = native.memoryNew(initial, maximum, is64);
      memories.set(this, handle);
      memoryObjects.set(handle, this);
    }
    get buffer() {
      return native.memoryBuffer(memoryHandle(this, 'WebAssembly.Memory.buffer'));
    }
    grow(delta) {
      const api = 'WebAssembly.Memory.grow()';
      const handle = memoryHandle(this, api);
      return native.memoryGrow(handle, enforceAddress(delta, native.memoryIs64(handle), api, 'Argument 0'));
    }
  }
  tag(Memory.prototype, 'WebAssembly.Memory');

  const tableHandle = (table, api) => {
    const handle = tables.get(table);
    if (handle === undefined) throw new TypeErrorCtor(`${api}: Receiver is not a WebAssembly.Table`);
    return handle;
  };
  class Table {
    constructor(descriptor) {
      const value = arguments[1];
      const api = 'WebAssembly.Table()';
      if (!isObject(descriptor)) throw new TypeErrorCtor(`${api}: Argument 0 must be a table descriptor`);
      const element = referenceType(descriptor.element, api, 'element');
      const is64 = addressIs64(descriptor, api);
      const initial = descriptorProperty(descriptor, 'initial', api, MAX_TABLE_SIZE, true, is64);
      const maximum = descriptorProperty(descriptor, 'maximum', api, is64 ? 0xFFFFFFFFFFFFFFFFn : 0xFFFFFFFF, false, is64);
      if (maximum !== undefined && maximum < initial)
        throw new RangeErrorCtor(`${api}: Property 'maximum': value ${maximum} is below the lower bound ${initial}`);
      const handle = native.tableNew(element, initial, maximum, value !== undefined, value, is64);
      tables.set(this, handle);
      tableObjects.set(handle, this);
    }
    get length() {
      return native.tableLength(tableHandle(this, 'WebAssembly.Table.length'));
    }
    grow(delta) {
      const value = arguments[1];
      const api = 'WebAssembly.Table.grow()';
      const handle = tableHandle(this, api);
      return native.tableGrow(handle, enforceAddress(delta, native.tableIs64(handle), api, 'Argument 0'), value !== undefined, value);
    }
    get(index) {
      const api = 'WebAssembly.Table.get()';
      const handle = tableHandle(this, api);
      return native.tableGet(handle, enforceAddress(index, native.tableIs64(handle), api, 'Argument 0'));
    }
    set(index) {
      const value = arguments[1];
      const api = 'WebAssembly.Table.set()';
      const handle = tableHandle(this, api);
      if (arguments.length < 1) throw new TypeErrorCtor(`${api}: Argument 0 is required`);
      native.tableSet(handle, enforceAddress(index, native.tableIs64(handle), api, 'Argument 0'), value !== undefined, value);
    }
  }
  tag(Table.prototype, 'WebAssembly.Table');

  const globalHandle = (object, api) => {
    const handle = globals.get(object);
    if (handle === undefined) throw new TypeErrorCtor(`${api}: Receiver is not a WebAssembly.Global`);
    return handle;
  };
  class Global {
    constructor(descriptor) {
      const value = arguments[1];
      const api = 'WebAssembly.Global()';
      if (!isObject(descriptor)) throw new TypeErrorCtor(`${api}: Argument 0 must be a global descriptor`);
      const mutable = !!descriptor.mutable;
      const type = StringCtor(descriptor.value);
      let valueType;
      if (type === 'i32' || type === 'i64' || type === 'f32' || type === 'f64' || type === 'externref') valueType = type;
      else if (type === 'anyfunc' || type === 'funcref') valueType = 'funcref';
      else throw new TypeErrorCtor(`${api}: Descriptor property 'value' must be a WebAssembly type`);
      // wasm-js.cc WebAssemblyGlobalImpl: a missing or undefined value is
      // the type's default (undefined itself for externref).
      const hasValue = arguments.length >= 2 && (value !== undefined || valueType === 'externref');
      const handle = native.globalNew(valueType, mutable, hasValue, value);
      globals.set(this, handle);
      globalObjects.set(handle, this);
    }
    get value() {
      return native.globalGet(globalHandle(this, 'get WebAssembly.Global.value'));
    }
    set value(value) {
      const api = 'set WebAssembly.Global.value';
      const handle = globalHandle(this, api);
      if (arguments.length < 1) throw new TypeErrorCtor(`${api}: Argument 0 is required`);
      native.globalSet(handle, value);
    }
    valueOf() {
      return native.globalGet(globalHandle(this, 'WebAssembly.Global.valueOf()'));
    }
  }
  tag(Global.prototype, 'WebAssembly.Global');

  // Asynchronous work resolves in a later turn (the spec queues a task;
  // V8 resolves from its compile job): yield once, then do it.
  const later = () => PromiseCtor.resolve();

  // Blink v8_wasm_response_extensions.cc StreamFromResponseCallback: the
  // Response checks, then its body bytes.
  const responseBytes = async (source, api) => {
    const response = await source;
    const ResponseCtor = global.Response;
    if (typeof ResponseCtor !== 'function' || !(response instanceof ResponseCtor))
      throw new TypeErrorCtor(`${api}: An argument must be provided, which must be a Response or Promise<Response> object`);
    const type = response.type;
    if (type !== 'basic' && type !== 'cors' && type !== 'default')
      throw new TypeErrorCtor(`${api}: Response.type must be 'basic', 'cors' or 'default'.`);
    if (!response.ok)
      throw new TypeErrorCtor(`${api}: HTTP status code is not ok`);
    // The spec disallows any parameters on Content-Type, so the whole
    // header value is compared (Response::ContentType, not MimeType).
    const contentType = response.headers.get('Content-Type');
    if (contentType === null || contentType.toLowerCase() !== 'application/wasm')
      throw new TypeErrorCtor(`${api}: Incorrect response MIME type. Expected 'application/wasm'.`);
    if (response.bodyUsed)
      throw new TypeErrorCtor(`${api}: Cannot compile WebAssembly.Module from an already read Response`);
    return new Uint8ArrayCtor(await response.arrayBuffer());
  };

  const WebAssembly = {
    validate(bytes) {
      return native.validate(viewOf(bytes, 'WebAssembly.validate()'));
    },
    compile(bytes) {
      const api = 'WebAssembly.compile()';
      let copy;
      try { copy = copyOf(bytes, api); } catch (error) { return PromiseCtor.reject(error); }
      return later().then(() => newModule(compileOrThrow(copy, api)));
    },
    instantiate(source) {
      const importObject = arguments[1];
      const api = 'WebAssembly.instantiate()';
      if (modules.has(source))
        return later().then(() => newInstance(source, importObject, api));
      let copy;
      try {
        copy = copyOf(source, api, 'Argument 0 must be a buffer source or a WebAssembly.Module object');
        if (importObject !== undefined && !isObject(importObject))
          throw new TypeErrorCtor(`${api}: Argument 1 must be an object`);
      } catch (error) {
        return PromiseCtor.reject(error);
      }
      return later()
        .then(() => newModule(compileOrThrow(copy, api)))
        .then(module => ({module, instance: newInstance(module, importObject, api)}));
    },
    compileStreaming(source) {
      const api = 'WebAssembly.compileStreaming()';
      return responseBytes(source, api).then(bytes => newModule(compileOrThrow(bytes, api)));
    },
    instantiateStreaming(source) {
      const importObject = arguments[1];
      const api = 'WebAssembly.instantiateStreaming()';
      if (importObject !== undefined && !isObject(importObject))
        return PromiseCtor.reject(new TypeErrorCtor(`${api}: Argument 1 must be an object`));
      return responseBytes(source, api)
        .then(bytes => newModule(compileOrThrow(bytes, api)))
        .then(module => ({module, instance: newInstance(module, importObject, api)}));
    },
  };
  // Methods: writable, configurable, non-enumerable (WebIDL namespace
  // operations as wasm-js.cc InstallFunc defines them).
  const namespace = {};
  for (const name of ['validate', 'compile', 'instantiate', 'compileStreaming', 'instantiateStreaming'])
    hidden(namespace, name, WebAssembly[name]);
  hidden(namespace, 'Module', Module);
  hidden(namespace, 'Instance', Instance);
  hidden(namespace, 'Memory', Memory);
  hidden(namespace, 'Table', Table);
  hidden(namespace, 'Global', Global);
  hidden(namespace, 'CompileError', CompileError);
  hidden(namespace, 'LinkError', LinkError);
  hidden(namespace, 'RuntimeError', RuntimeError);
  tag(namespace, 'WebAssembly');
  // Replaces the lazy accessor wasm.rs installed with V8's data
  // property (writable, configurable, non-enumerable).
  hidden(global, 'WebAssembly', namespace);
  return namespace;
})
