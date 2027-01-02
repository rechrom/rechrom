// The Web IDL runtime of the generated bindings (webidl_codegen emit_js;
// Blink platform/bindings/idl_member_installer.cc and the conversion
// helpers of bindings/core/v8): the realm's host entry points, receiver
// brand checks, interface / attribute / operation / iterable installers and
// the ECMAScript-to-IDL conversions the generated members call. At the top
// of the DOM bootstrap's scope, before every generated installation
// (`ComposeDOMBootstrap`), which ends with `idlCompleteBootstrap`.
// `install` / `wrap` are the realm runtime's native registration functions
// (javascript's InstallInterfacePrototype / RegisterBindingFunction on the
// global host). `idlMember(interface, index, kind)` creates a generated
// member's own native function (javascript's BindingMember: Blink's
// generated per-member V8 callbacks), called as `member(receiver, ...)`;
// the generated members make every host call through one, so no member
// name crosses per call. The other host entries are the realm's own
// algorithms: the brand check, native getter creation, the fetch() load
// and the [HTMLConstructor] step.
const install = __idlInstall, wrap = __idlRegister, idlMember = __idlMember;
const hostHasInterface = __domHasInterface, hostCreateGetter = __domCreateGetter;
const hostFetchStart = __fetchStart, hostHTMLConstruct = __htmlConstruct;
// `idlMember`'s kinds (javascript's HostBindingKind::FromIndex).
const IDL_SETTER = 0, IDL_OPERATION = 1, IDL_STATIC = 2, IDL_CONSTRUCTOR = 3,
  IDL_FACTORY = 4, IDL_STRINGIFIER = 5, IDL_ITERATE = 6, IDL_HANDLER_GET = 7,
  IDL_HANDLER_SET = 8;
// JSEventHandler::InvokeInternal (js_event_handler.cc:72-209): the
// handler is called with the Event, or with special error event handling
// (an ErrorEvent `error` at a Window) with its message, filename, lineno,
// colno and error; an OnBeforeUnloadEventHandler's return value converts to
// DOMString? (no BeforeUnloadEvent exists to take it); special error
// handling cancels on true, every other handler on false.
const handlerApply = Reflect.apply, handlerString = String;
wrap('__callEventHandler',function(callback,event,specialError,beforeUnload){
  const result=specialError
    ?handlerApply(callback,this,[event.message,event.filename,event.lineno,event.colno,event.error])
    :handlerApply(callback,this,[event]);
  if(result===undefined||result===null)return;
  if(beforeUnload){handlerString(result);return;}
  if(specialError?result===true:result===false)event.preventDefault();
});
// JSEventHandlerForContentAttribute::GetCompiledHandler
// (js_event_handler_for_content_attribute.cc:181-255): V8's CompileFunction
// with the parameter list and the context extensions document, form owner
// and element (outermost first). QuickJS has no CompileFunction with
// context extensions: the realm-original Function constructor compiles a
// sloppy outer function whose nested `with` statements (V8's extensions are
// with-contexts too) hold the scope objects, named through `this` so no
// identifier joins the handler's scope chain; an absent scope is an empty
// null-prototype object. A body that is not parsable throws its SyntaxError
// to the caller, which reports it and leaves the handler null (cc:233-242).
const handlerFunction = Function, handlerDefineProperty = Object.defineProperty;
const handlerEmptyScope = Object.freeze(Object.create(null));
wrap('__compileEventHandler',function(name,parameters,body,document,form,element){
  const compiled=handlerApply(handlerFunction(
    'with(this[0])with(this[1])with(this[2])return function('+parameters+'){\n'+body+'\n}'),
    [document===null?handlerEmptyScope:document,form===null?handlerEmptyScope:form,
     element===null?handlerEmptyScope:element],[]);
  handlerDefineProperty(compiled,'name',{value:name});
  return compiled;
});
// v8::JSON::Parse / Stringify: the realm's intrinsic JSON functions,
// captured before author script can replace them (Body.json,
// Response.json, XMLHttpRequest's json response).
wrap('__jsonParse',JSON.parse);
wrap('__jsonStringify',JSON.stringify);
// core/streams' ArrayBuffer steps (Blink's DOMArrayBuffer /
// DOMArrayBufferView operations in readable_byte_stream_controller.cc,
// readable_stream_byob_reader.cc and readable_stream_byob_request.cc:
// TransferArrayBuffer, IsDetachedBuffer, view creation and inspection, the
// CopyDataBlockBytes and CloneArrayBuffer steps) over the realm's
// intrinsics, captured before author script can replace them. `op`:
// 0 view facts [constructor name, byteOffset, byteLength, element size,
// buffer, buffer byteLength, detached] or null; 1 transfer; 2 new buffer;
// 3 new view (name, buffer, byteOffset, length); 4 copy (to, toOffset,
// from, fromOffset, count); 5 clone (buffer, begin, end); 6 detached;
// 7 byteLength.
const streamsIsView = ArrayBuffer.isView, streamsBuffer = ArrayBuffer;
const streamsBufferPrototype = ArrayBuffer.prototype, streamsDataView = DataView;
const streamsDescriptor = (object, name) => Object.getOwnPropertyDescriptor(object, name).get;
const streamsBufferByteLength = streamsDescriptor(streamsBufferPrototype, 'byteLength');
const streamsBufferDetached = streamsDescriptor(streamsBufferPrototype, 'detached');
const streamsBufferTransfer = streamsBufferPrototype.transfer, streamsBufferSlice = streamsBufferPrototype.slice;
const streamsTypedArray = Object.getPrototypeOf(Uint8Array);
const streamsTypedBuffer = streamsDescriptor(streamsTypedArray.prototype, 'buffer');
const streamsTypedOffset = streamsDescriptor(streamsTypedArray.prototype, 'byteOffset');
const streamsTypedLength = streamsDescriptor(streamsTypedArray.prototype, 'byteLength');
const streamsTypedTag = streamsDescriptor(streamsTypedArray.prototype, Symbol.toStringTag);
const streamsViewBuffer = streamsDescriptor(DataView.prototype, 'buffer');
const streamsViewOffset = streamsDescriptor(DataView.prototype, 'byteOffset');
const streamsViewLength = streamsDescriptor(DataView.prototype, 'byteLength');
const streamsViews = {Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array,
  Uint32Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array, DataView};
if (typeof Float16Array === 'function') streamsViews.Float16Array = Float16Array;
const streamsCall = Reflect.apply, streamsUint8 = Uint8Array, streamsSet = Uint8Array.prototype.set;
wrap('__streamsArrayBuffer',function(op,a,b,c,d,e){
  switch(op){
  case 0:{
    if(!streamsIsView(a))return null;
    const tag=streamsCall(streamsTypedTag,a,[]);
    const name=tag===undefined?'DataView':tag;
    const buffer=name==='DataView'?streamsCall(streamsViewBuffer,a,[]):streamsCall(streamsTypedBuffer,a,[]);
    const detached=streamsCall(streamsBufferDetached,buffer,[]);
    const offset=detached?0:(name==='DataView'?streamsCall(streamsViewOffset,a,[]):streamsCall(streamsTypedOffset,a,[]));
    const length=detached?0:(name==='DataView'?streamsCall(streamsViewLength,a,[]):streamsCall(streamsTypedLength,a,[]));
    const size=name==='DataView'?1:streamsViews[name].BYTES_PER_ELEMENT;
    return [name,offset,length,size,buffer,streamsCall(streamsBufferByteLength,buffer,[]),detached];
  }
  case 1:return streamsCall(streamsBufferTransfer,a,[]);
  case 2:return new streamsBuffer(a);
  case 3:return new streamsViews[a](b,c,d);
  case 4:streamsCall(streamsSet,new streamsUint8(a,b,e),[new streamsUint8(c,d,e)]);return;
  case 5:return streamsCall(streamsBufferSlice,a,[b,c]);
  case 6:return streamsCall(streamsBufferDetached,a,[]);
  case 7:return streamsCall(streamsBufferByteLength,a,[]);
  }
});
// Blink's IDLMemberInstaller installs ordinary members on interface prototypes.
// Let the engine choose own/author/native descriptors, then validate the native
// declaring-interface brand of the actual receiver. Never infer it from `instanceof`.
const attributeString = String, attributeTypeError = TypeError;
// Blink's generated bindings read an immutable native wrapper type tag in the
// same call frame. Rechrom's equivalent tag lives behind the host boundary, so
// retain successful checks by interface instead of crossing that boundary for
// every method and setter on the same wrapper. Only positive results are
// cached: author objects and proxies still take the native validation path on
// every attempted invocation, and changing a prototype never grants a brand.
const interfaceBrands = new Map();
function hasInterface(receiver, name) {
  // [[IsHTMLDDA]] changes typeof, but the native receiver is still an object.
  if (receiver === null || (typeof receiver !== 'object' && typeof receiver !== 'function'
      && !(typeof receiver === 'undefined' && receiver !== undefined))) return false;
  let branded = interfaceBrands.get(name);
  if (branded?.has(receiver)) return true;
  if (!hostHasInterface(receiver, name)) return false;
  if (!branded) interfaceBrands.set(name, branded = new WeakSet());
  branded.add(receiver);
  return true;
}
function requireInterface(receiver, name) {
  if (!hasInterface(receiver, name)) throw new attributeTypeError('Illegal invocation');
}
function attributeDOMString(value) {
  if (typeof value === 'symbol') throw new attributeTypeError('Cannot convert a Symbol to DOMString');
  return attributeString(value);
}
const nullToEmptyString = value => value === null ? '' : attributeDOMString(value);
const nullableString = value => value == null ? '' : attributeDOMString(value);
// WebIDL runtime of the generated bindings (crates/script/webapi/webidl_codegen
// emit_js; Blink platform/bindings/idl_member_installer.cc and the
// conversion helpers of bindings/core/v8). Called while the generated
// installation above runs and from its members.
function idlInterface(cls, name, length, global) {
  Object.defineProperty(cls, 'length', {value:length, configurable:true});
  if (global) Object.defineProperty(globalThis, name, {value:cls, writable:true, configurable:true});
  Object.defineProperty(cls.prototype, Symbol.toStringTag, {value:name, configurable:true});
}
// bind_gen/interface.py:4469-4474,4498 and idl_member_installer.cc:
// 245-252,355-362. [Global] has one actual instance. Non-global
// [LegacyUnforgeable] members go on every wrapper, including subclasses.
// Each template entry is a name and either a getter/setter pair or a
// method followed by null. A getter without a setter uses undefined.
const idlInstanceMembers = new WeakMap();
function idlInstanceMember(prototype, member, getOrMethod, set) {
  let entries = idlInstanceMembers.get(prototype);
  if (!entries) idlInstanceMembers.set(prototype, entries = []);
  entries.push(member, getOrMethod, set);
}
function idlInstallInterface(name, prototype) {
  const parent = Object.getPrototypeOf(prototype);
  const entries = idlInstanceMembers.get(prototype);
  if (entries) {
    install(name, prototype, parent, ...entries);
    idlInstanceMembers.delete(prototype);
  } else {
    install(name, prototype, parent);
  }
}
// A namespace object (Web IDL 3.13; css.idl's CSS): an ordinary object
// (its [[Prototype]] is %Object.prototype%) with the namespace's class
// string, a writable, configurable, non-enumerable global property.
function idlNamespace(object, name) {
  Object.defineProperty(object, Symbol.toStringTag, {value:name, configurable:true});
  Object.defineProperty(globalThis, name, {value:object, writable:true, configurable:true});
}
// A promise-returning operation's exception becomes a rejected promise
// (Web IDL 3.7.7; Blink's ExceptionToRejectPromiseScope), through the
// realm's intrinsic Promise.reject.
const idlRejected = Promise.reject.bind(Promise);
function idlConstants(cls, entries) {
  for (const [name, value] of entries) {
    Object.defineProperty(cls, name, {value, enumerable:true});
    Object.defineProperty(cls.prototype, name, {value, enumerable:true});
  }
}
function idlAttribute(prototype, interfaceName, member, lenient, setter, unforgeable) {
  const descriptor = {configurable:!unforgeable, enumerable:true,
    get: hostCreateGetter(interfaceName, member, lenient)};
  if (setter) {
    Object.defineProperty(setter, 'name', {value:'set ' + member, configurable:true});
    descriptor.set = setter;
  }
  if (unforgeable && prototype !== globalThis)
    idlInstanceMember(prototype, member, descriptor.get, setter);
  else Object.defineProperty(prototype, member, descriptor);
}
// Ordinary prototype attributes in declaration order, like Blink's
// IDLMemberInstaller::InstallAttributes (idl_member_installer.cc:120-205).
// A string is a readonly entry. Writable entries carry their local
// callback index, conversion and setter flags. Resolve S once per realm.
// Event handlers carry the member, index and lenient-this flag. Window
// installs these on the global object and uses its own receiver check.
function idlAttributes(prototype, interfaceName, entries, isGlobal) {
  for (let i = 0; i < entries.length; ++i) {
    const entry = entries[i];
    if (typeof entry === 'string') {
      idlAttribute(prototype, interfaceName, entry, false, undefined, false);
      continue;
    }
    if (entry.length === 3) {
      idlEventHandler(prototype, interfaceName, entry[0], entry[1], entry[2], isGlobal);
      continue;
    }
    const member = entry[0], S = idlMember(interfaceName, entry[1], IDL_SETTER);
    const convert = entry[2], reactions = entry[3], raises = entry[4];
    const prefix = raises && "Failed to set the '" + member + "' property on '" + interfaceName + "': ";
    idlAttribute(prototype, interfaceName, member, false, function(value) {
      requireInterface(this, interfaceName);
      const result = S(this, convert(value), reactions);
      if (raises) idlRaise(result, prefix);
    }, false);
  }
}
// ObservableArray<T> (bindings/core/v8/observable_array_exotic_object_handler.h:
// 52-403, 449-528). An Array proxy per attribute and receiver. The native
// owner supplies the current sequence; the target holds only expandos.
// Array methods therefore use the same index and length traps as direct
// writes. No method on Array.prototype is replaced.
const observableArrayProxy = Proxy, observableRangeError = RangeError;
const {get: observableGet, set: observableSet, has: observableHas,
       ownKeys: observableKeys, defineProperty: observableDefine,
       deleteProperty: observableDelete, getOwnPropertyDescriptor: observableDescriptor} = Reflect;
function idlObservableArrayAttribute(prototype, interfaceName, member, index, elementType) {
  const native = hostCreateGetter(interfaceName, member, false);
  const S = idlMember(interfaceName, index, IDL_SETTER);
  const cache = new WeakMap();
  const prefix = "Failed to set the '" + member + "' property on '" + interfaceName + "': ";
  const convert = v => idlInterfaceValue(v, elementType, prefix + "Failed to convert value to '" + elementType + "'.");
  const indexed = key => typeof key === 'string' && (key >>> 0) !== 0xffffffff &&
    attributeString(key >>> 0) === key;
  function get() {
    requireInterface(this, interfaceName);
    let proxy = cache.get(this);
    if (proxy !== undefined) return proxy;
    const owner = this;
    const read = () => handlerApply(native, owner, []);
    function setIndex(key, value) {
      if (+key > read().length) return false;
      idlRaise(S(owner, +key, false, convert(value)), prefix);
      return true;
    }
    function setLength(value) {
      const length = value >>> 0;
      if (length !== +value) throw new observableRangeError('The provided length is invalid.');
      const size = read().length;
      if (length > size) return false;
      if (length < size) idlRaise(S(owner, length, false), prefix);
      return true;
    }
    proxy = new observableArrayProxy([], {
      __proto__: null,
      get(target, key) {
        if (key === 'length') return read().length;
        if (!indexed(key)) return observableGet(target, key);
        const list = read();
        return +key < list.length ? list[key] : undefined;
      },
      has(target, key) {
        return indexed(key) ? +key < read().length : observableHas(target, key);
      },
      getOwnPropertyDescriptor(target, key) {
        if (key === 'length' || indexed(key)) return observableDescriptor(read(), key);
        return observableDescriptor(target, key);
      },
      ownKeys(target) {
        const keys = [], length = read().length, props = observableKeys(target);
        for (let i = 0; i < length; ++i) keys[i] = attributeString(i);
        for (let i = 0; i < props.length; ++i) keys[length + i] = props[i];
        return keys;
      },
      set(target, key, value) {
        if (key === 'length') return setLength(value);
        if (indexed(key)) return setIndex(key, value);
        return observableSet(target, key, value);
      },
      defineProperty(target, key, desc) {
        const isLength = key === 'length';
        if (!isLength && !indexed(key)) return observableDefine(target, key, desc);
        if ('get' in desc || 'set' in desc || desc.writable === false ||
            desc.configurable === isLength || desc.enumerable === isLength) return false;
        if (isLength) setLength(desc.value);
        else setIndex(key, desc.value);
        return true;
      },
      deleteProperty(target, key) {
        if (key === 'length') return false;
        if (!indexed(key)) return observableDelete(target, key);
        if (+key !== read().length - 1) return false;
        idlRaise(S(owner, +key, false), prefix);
        return true;
      },
      preventExtensions() { return false; }
    });
    cache.set(this, proxy);
    return proxy;
  }
  // PerformAttributeSet (observable_array_exotic_object_handler.h:405-433).
  // Conversion precedes clearing. If an adoption callback throws, the
  // successfully adopted prefix remains visible through existing references.
  function set(value) {
    requireInterface(this, interfaceName);
    const items = idlSequence(value, convert, prefix + 'The provided value cannot be converted to a sequence.');
    idlRaise(S(this, null, false, ...items), prefix);
  }
  Object.defineProperty(get, 'name', {value:'get ' + member, configurable:true});
  Object.defineProperty(set, 'name', {value:'set ' + member, configurable:true});
  Object.defineProperty(prototype, member, {get, set, configurable:true, enumerable:true});
}
// A FrozenArray<Element>? element-array reflection (Element::
// GetElementArrayAttribute, element.cc:1609-1649): the getter returns the
// element's cached attr-associated elements while their contents equal the
// current ones, else a new frozen array it caches (Document's
// CachedAttrAssociatedElementsMap, per element and attribute); null clears
// the cache.
const elementArrayCache = new WeakMap(), elementArrayFreeze = Object.freeze,
  elementArrayApply = Reflect.apply, elementArrayDefine = Object.defineProperty;
function idlElementArrayAttribute(prototype, interfaceName, member, lenient, setter, unforgeable) {
  const native = hostCreateGetter(interfaceName, member, lenient);
  const get = function() {
    const elements = elementArrayApply(native, this, []);
    if (elements === undefined) return elements;
    let cache = elementArrayCache.get(this);
    if (elements === null) {
      if (cache !== undefined) delete cache[member];
      return null;
    }
    if (cache === undefined) {
      cache = {__proto__: null};
      elementArrayCache.set(this, cache);
    }
    const cached = cache[member];
    if (cached !== undefined && cached.length === elements.length) {
      let same = true;
      for (let i = 0; i < elements.length; i++) {
        if (cached[i] !== elements[i]) { same = false; break; }
      }
      if (same) return cached;
    }
    const frozen = elementArrayFreeze(elements);
    cache[member] = frozen;
    return frozen;
  };
  elementArrayDefine(get, 'name', {value: 'get ' + member, configurable: true});
  const descriptor = {configurable: !unforgeable, enumerable: true, get};
  if (setter) {
    elementArrayDefine(setter, 'name', {value: 'set ' + member, configurable: true});
    descriptor.set = setter;
  }
  if (unforgeable && prototype !== globalThis)
    idlInstanceMember(prototype, member, get, setter);
  else elementArrayDefine(prototype, member, descriptor);
}
// An EventHandler attribute (Blink bind_gen attribute.py `is_event_handler`:
// EventTarget::GetAttributeEventListener / SetAttributeEventListener with
// the attribute name minus `on`) at registration index `index`: its two
// member functions. The host converts the value (a function installs a
// JSEventHandler, anything else clears it).
function idlEventHandler(target, interfaceName, member, index, lenient, isGlobal) {
  const getHandler = idlMember(interfaceName, index, IDL_HANDLER_GET);
  const setHandler = idlMember(interfaceName, index, IDL_HANDLER_SET);
  const get = isGlobal
    ? function() { idlGlobalReceiver(this); return getHandler(globalThis); }
    : function() {
        if (lenient && !hasInterface(this, interfaceName)) return undefined;
        requireInterface(this, interfaceName);
        return getHandler(this);
      };
  const set = isGlobal
    ? function(value) { idlGlobalReceiver(this); setHandler(globalThis, value); }
    : function(value) {
        if (lenient && !hasInterface(this, interfaceName)) return;
        requireInterface(this, interfaceName);
        setHandler(this, value);
      };
  Object.defineProperty(get, 'name', {value:'get ' + member, configurable:true});
  Object.defineProperty(set, 'name', {value:'set ' + member, configurable:true});
  Object.defineProperty(target, member, {configurable:true, enumerable:true, get, set});
}
function idlOperation(target, member, length, method, unforgeable) {
  Object.defineProperties(method, {name:{value:member, configurable:true}, length:{value:length, configurable:true}});
  if (unforgeable && target !== globalThis)
    idlInstanceMember(target, member, method, null);
  else Object.defineProperty(target, member, {configurable:!unforgeable, enumerable:true, writable:!unforgeable, value:method});
}
// Ordinary operation signatures with up to two single-slot arguments.
// Keep the native call's precise wire width and left-to-right conversions.
// Do not allocate an argument array or look up a member on invocation.
function idlMethod(prototype, interfaceName, member, index, length, raises, first, second) {
  const M = idlMember(interfaceName, index, IDL_OPERATION);
  const prefix = "Failed to execute '" + member + "' on '" + interfaceName + "': ";
  // IDLMemberInstaller (idl_member_installer.cc:147-165) installs
  // non-constructable operations. Method syntax preserves this and
  // arguments without giving the function a constructor prototype.
  idlOperation(prototype, member, length, {invoke(a, b) {
    requireInterface(this, interfaceName);
    if (length) idlArity(arguments.length, length, prefix);
    const result = second ? M(this, first(a), second(b)) : first ? M(this, first(a)) : M(this);
    return raises ? idlRaise(result, prefix) : result;
  }}.invoke, false);
}
// A regular member of the [Global] interface (Window): its receiver is the
// global object itself; an undefined or null this value selects it (Web IDL
// 3.7.6 / 3.7.7 "If thisValue is null or undefined, set O to the realm's
// global object").
function idlGlobalReceiver(receiver) {
  // A different realm observes this global through its WindowProxy.
  // Recheck the native target on every call, including after navigation.
  if (receiver != null && receiver !== globalThis && !hostHasInterface(receiver, 'Window'))
    throw new TypeError('Illegal invocation');
}
// Web IDL 3.7.6 and bind_gen/interface.py:413-435. Check the native
// receiver before argument conversion. Keep its identity for dispatch,
// without reading a replaceable method or property on the target.
function idlWindowOperationReceiver(receiver) {
  if (receiver === undefined || receiver === null || receiver === globalThis)
    return globalThis;
  if (!hostHasInterface(receiver, 'Window', true))
    throw new TypeError('Illegal invocation');
  return receiver;
}
// Web IDL 3.7.7, LocalWindowProxy::SetupWindowPrototypeChain
// (local_window_proxy.cc:409-433). Keep the usual native brand check for
// wrappers. A WindowProxy can change targets, so never cache its brand.
function idlEventTargetReceiver(receiver) {
  if (receiver === undefined || receiver === null) receiver = globalThis;
  return hasInterface(receiver, 'EventTarget') ? receiver : idlWindowOperationReceiver(receiver);
}
// Web IDL 3.7.9 iterable declarations (Blink bind_gen make_iterable and
// bindings/core/v8/iterable.h): entries / keys / values / forEach /
// @@iterator on the interface prototype and a "<Name> Iterator" prototype
// (whose [[Prototype]] is %IteratorPrototype%). next() asks the native for
// the item at the iterator's index of the current values to iterate over:
// a [key, value] pair, the value of a value iterator, or null at the end.
// Called while the generated installation runs, so it reads only what is
// already initialized.
function idlIterable(prototype, name, pair) {
  const iterate = idlMember(name, 0, IDL_ITERATE);
  const iteratorPrototype = Object.create(Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]())));
  const states = new WeakMap();
  const create = (target, kind) => {
    const iterator = Object.create(iteratorPrototype);
    states.set(iterator, {target, kind, index: 0});
    return iterator;
  };
  const next = function next() {
    const state = states.get(this);
    if (state === undefined) throw new TypeError('Illegal invocation');
    if (state.target === null) return {value: undefined, done: true};
    const item = iterate(state.target, state.index);
    if (item == null) { state.target = null; return {value: undefined, done: true}; }
    state.index++;
    // Blink bindings/core/v8/iterable.h:132-154, ValueSyncIterationSource.
    // The value is also its key. Indexed getters use idlArrayIterable below.
    if (!pair) return {value: state.kind === 'entry' ? [item, item] : item, done: false};
    return {value: state.kind === 'key' ? item[0] : state.kind === 'value' ? item[1] : [item[0], item[1]], done: false};
  };
  Object.defineProperty(iteratorPrototype, 'next', {value: next, writable: true, enumerable: true, configurable: true});
  Object.defineProperty(iteratorPrototype, Symbol.toStringTag, {value: name + ' Iterator', configurable: true});
  const method = (member, kind) => {
    const f = {[member]() { requireInterface(this, name); return create(this, kind); }}[member];
    Object.defineProperty(f, 'length', {value: 0, configurable: true});
    Object.defineProperty(prototype, member, {value: f, writable: true, enumerable: true, configurable: true});
    return f;
  };
  const entries = method('entries', 'entry');
  method('keys', 'key');
  method('values', 'value');
  const forEach = {forEach(callback, thisArg = undefined) {
    requireInterface(this, name);
    if (typeof callback !== 'function')
      throw new TypeError("Failed to execute 'forEach' on '" + name + "': The callback provided as parameter 1 is not a function.");
    for (let index = 0; ; index++) {
      const item = iterate(this, index);
      if (item == null) return;
      if (pair) Reflect.apply(callback, thisArg, [item[1], item[0], this]);
      // ValueSyncIterationSource::ForEach (iterable.h:158-181).
      else Reflect.apply(callback, thisArg, [item, item, this]);
    }
  }}.forEach;
  Object.defineProperty(forEach, 'length', {value: 1, configurable: true});
  Object.defineProperty(prototype, 'forEach', {value: forEach, writable: true, enumerable: true, configurable: true});
  Object.defineProperty(prototype, Symbol.iterator, {value: pair ? entries : prototype.values, writable: true, configurable: true});
}
// A value iterator over an indexed property getter: %Array.prototype%'s
// entries / keys / values / forEach, and values as @@iterator.
function idlArrayIterable(prototype) {
  for (const member of ['entries', 'keys', 'values', 'forEach'])
    Object.defineProperty(prototype, member, {value: Array.prototype[member], writable: true, enumerable: true, configurable: true});
  Object.defineProperty(prototype, Symbol.iterator, {value: Array.prototype.values, writable: true, configurable: true});
}
// The structured wire (webidl_codegen Wire::Structured,
// webapi_bindings::idl::WireStructured): a converted value appends
// `0, value`; a sequence (Web IDL 3.2.27) `1, count, items...`; a record
// (3.2.28: the enumerable own properties in [[OwnPropertyKeys]] order)
// `2, count, key, value...`.
function idlSequenceFlat(value, convert, message, out) {
  if (value === null || (typeof value !== 'object' && typeof value !== 'function')) throw new TypeError(message);
  const method = value[Symbol.iterator];
  if (typeof method !== 'function') throw new TypeError(message);
  const at = out.length;
  out.push(1, 0);
  const iterator = Reflect.apply(method, value, []);
  let count = 0;
  for (let step = iterator.next(); !step.done; step = iterator.next()) { convert(step.value, out); count++; }
  out[at + 1] = count;
}
function idlRecordFlat(value, convertKey, convert, message, out) {
  if (value === null || (typeof value !== 'object' && typeof value !== 'function')) throw new TypeError(message);
  const at = out.length;
  out.push(2, 0);
  let count = 0;
  for (const key of Reflect.ownKeys(value)) {
    const descriptor = Reflect.getOwnPropertyDescriptor(value, key);
    if (descriptor === undefined || !descriptor.enumerable) continue;
    out.push(convertKey(key));
    convert(value[key], out);
    count++;
  }
  out[at + 1] = count;
}
// Web IDL 3.2.24 steps 12-13: an object with @@iterator converts to the
// union's sequence member, any other object to its record member.
function idlUnionFlat(value, sequence, record, other, out) {
  if (value !== null && (typeof value === 'object' || typeof value === 'function')) {
    if (sequence !== null && value[Symbol.iterator] !== undefined) return sequence(value, out);
    if (record !== null) return record(value, out);
  }
  other(value, out);
}
function idlArity(count, required, prefix) {
  if (count < required)
    throw new attributeTypeError(prefix + required + ' argument' + (required === 1 ? '' : 's') +
                                 ' required, but only ' + count + ' present.');
}
// ExceptionState::ThrowDOMException crosses as an {exceptionName, message}
// record (webapi_bindings::dom_exception). `context` is the member's
// ExceptionContext prefix ("Failed to execute 'op' on 'Interface': ", the
// generated member's), which ExceptionState::AddExceptionContext
// (exception_state.cc) puts before a non-empty message; a message that
// already names its context keeps it (javascript's
// HostExceptionContext::AddExceptionContext, for the host's TypeErrors).
const idlStartsWith = Function.prototype.call.bind(String.prototype.startsWith);
// javascript's HasExceptionContext: an ExceptionMessages context prefix
// (FailedToConstruct / Execute / Get / Set / Delete, the named and indexed
// property forms, FailedToEnumerate), not any message starting "Failed to".
const idlContextForms = ["construct '", "execute '", "read the '", "set the '", "get the '",
  "delete the '", 'read a named property', 'set a named property', 'delete a named property',
  'read an indexed property', 'set an indexed property', 'delete an indexed property',
  "enumerate the properties of '"];
function idlHasExceptionContext(message) {
  if (!idlStartsWith(message, 'Failed to ')) return false;
  for (let i = 0; i < idlContextForms.length; i++)
    if (idlStartsWith(message, idlContextForms[i], 10)) return true;
  return false;
}
function idlAddExceptionContext(message, context) {
  if (context === undefined || typeof message !== 'string' || message === '' ||
      idlHasExceptionContext(message) || message === 'Illegal invocation' ||
      message === 'Illegal constructor')
    return message;
  return context + message;
}
function idlRaise(result, context) {
  if (result !== null && typeof result === 'object' && typeof result.exceptionName === 'string')
    throw new DOMException(idlAddExceptionContext(result.message, context), result.exceptionName);
  return result;
}
// Web IDL 3.2.24: perform each property read and conversion before
// touching the next field. Native dictionary defaults see undefined.
const idlBool = value => !!value, idlNumber = value => +value;
function idlField(object, name, convert) {
  const value = object == null ? undefined : object[name];
  return value === undefined ? undefined : convert(value);
}
function idlDOMString(value) {
  if (typeof value === 'symbol') throw new attributeTypeError('Cannot convert a Symbol value to a string');
  return attributeString(value);
}
// Web IDL 3.2.20 enumeration: ToString, then a TypeError when the string is
// not one of the enumeration values (NativeValueTraits<IDLEnum>). `values`
// is the generated literal list; it is scanned without Array.prototype.
function idlEnumValue(string, values, prefix, type) {
  for (let i = 0; i < values.length; i++) if (values[i] === string) return string;
  throw new attributeTypeError(prefix + "The provided value '" + string +
      "' is not a valid enum value of type " + type + '.');
}
function idlInterfaceValue(value, name, message) {
  if (!hasInterface(value, name)) throw new attributeTypeError(message);
  return value;
}
function idlCallback(value, message) {
  if (typeof value !== 'function') throw new attributeTypeError(message);
  return value;
}
// A callback interface value (Blink V8 callback interfaces,
// callback_interface_base.cc): a callable object is invoked itself (with the
// callback this value); any other object's `operation` is looked up each time
// it is called and invoked with the object as this. The host holds one
// function per object and operation, so the same object always names the
// same registration (EventTarget.removeEventListener).
const callbackInterfaceFunctions = new WeakMap();
function idlCallbackInterface(value, operation, message) {
  if (typeof value === 'function') return value;
  if (typeof value !== 'object' || value === null) throw new attributeTypeError(message);
  let functions = callbackInterfaceFunctions.get(value);
  if (!functions) callbackInterfaceFunctions.set(value, functions = new Map());
  let call = functions.get(operation);
  if (!call) {
    call = function(...args) {
      const method = value[operation];
      if (typeof method !== 'function')
        throw new attributeTypeError("The '" + operation + "' property of the callback interface is not callable.");
      return Reflect.apply(method, value, args);
    };
    functions.set(operation, call);
  }
  return call;
}
function idlObject(value, message) {
  if ((typeof value !== 'object' || value === null) && typeof value !== 'function') throw new attributeTypeError(message);
  return value;
}
function idlThrow(message) { throw new attributeTypeError(message); }
// Once every area's interfaces are installed: the host's captures of the
// realm's original generated members it calls by name (Blink calls the
// same C++ methods directly), so author replacements of the prototypes'
// members never reach native callers.
function idlCompleteBootstrap() {
  const target = EventTarget.prototype;
  // MediaQueryList.addListener / removeListener (addDeprecatedListener)
  // and the host's listener registration.
  wrap('__eventTargetAddListener', target.addEventListener);
  wrap('__eventTargetRemoveListener', target.removeEventListener);
  wrap('addEventListener', target.addEventListener);
  wrap('removeEventListener', target.removeEventListener);
  wrap('dispatchEvent', target.dispatchEvent);
  // fetch() invokes the initial value of Request as constructor with its
  // input and init (global_fetch.cc:79-85); the facade starts the load of
  // that Request (`__fetchStart`) and returns its promise.
  const InitialRequest = Request;
  wrap('__fetchRequest', function(input, init) {
    return hostFetchStart(new InitialRequest(input, init));
  });
  // Fullscreen's change and error events (fullscreen.cc:522-542 FireEvent:
  // bubbles and composed, at the element when it is connected, else at its
  // document), fired by the facade's Window task before it settles
  // requestFullscreen / exitFullscreen's promise.
  const dispatch = target.dispatchEvent, InitialEvent = Event;
  const connected = Object.getOwnPropertyDescriptor(Node.prototype, 'isConnected').get;
  const ownerDocument = Object.getOwnPropertyDescriptor(Node.prototype, 'ownerDocument').get;
  wrap('__fireFullscreenEvent', function(element, type) {
    const at = Reflect.apply(connected, element, []) ? element : Reflect.apply(ownerDocument, element, []);
    Reflect.apply(dispatch, at, [new InitialEvent(type, {bubbles: true, composed: true})]);
  });
  // Performance::now is the realm global host's native number operation
  // (V8Performance::NowOperationCallback: no host dispatch). Performance is
  // [Exposed=(Window,Worker)]: a realm whose global is not a Window (the
  // frameless DOM bindings) has no timing owner and installs no `now`.
  if (typeof __performanceNow === 'function')
    Object.defineProperty(Performance.prototype, 'now',
        {value: __performanceNow, writable: true, enumerable: true, configurable: true});
  // WindowProperties (window_properties.cc/.h; Web IDL 3.7.4 "named
  // properties object"): the realm host creates the exotic object whose
  // named getter (WindowProperties::AnonymousNamedGetter) answers the
  // Window's child frames by name and its Document's named elements; it
  // replaces the generated [LegacyNoInterfaceObject] WindowProperties
  // prototype between Window.prototype and EventTarget.prototype, so own
  // and inherited global properties win over named access.
  if (typeof __windowNamedProperties === 'function' && typeof Window === 'function') {
    const properties = __windowNamedProperties();
    Object.defineProperty(properties, Symbol.toStringTag, {value: 'WindowProperties', configurable: true});
    Object.setPrototypeOf(Window.prototype, properties);
  }
  // The engine's global object carries its own @@toStringTag 'global'
  // (quickjs.c js_global_funcs); V8's global, which Blink's Window and
  // WorkerGlobalScope wrap, has none, so the class string comes from the
  // interface prototype ('[object Window]', WebIDL 3.7.6 "class string").
  if (Object.getOwnPropertyDescriptor(globalThis, Symbol.toStringTag)?.value === 'global') {
    delete globalThis[Symbol.toStringTag];
  }
}
// [HTMLConstructor] (Blink V8HTMLConstructor::HtmlConstructor,
// v8_html_constructor.cc:25-167): the generated HTML element interfaces'
// constructors. The Window's CustomElementRegistry finds NewTarget's
// definition, takes the element from its construction stack (an upgrade)
// or creates it (`new`) and answers it with its prototype, set here.
const idlSetPrototypeOf = Object.setPrototypeOf;
function constructHTMLElement(newTarget, activeInterface, tag) {
  const [element, prototype] = hostHTMLConstruct(newTarget, activeInterface, tag);
  idlSetPrototypeOf(element, prototype);
  return element;
}
// Web IDL 3.2.27 sequence<T>: iterate the object's @@iterator and convert
// each value. The converted values cross as the remaining host arguments.
function idlSequence(value, convert, message) {
  if (value === null || (typeof value !== 'object' && typeof value !== 'function')) throw new attributeTypeError(message);
  const method = value[Symbol.iterator];
  if (typeof method !== 'function') throw new attributeTypeError(message);
  const iterator = method.call(value), result = [];
  for (let step = iterator.next(); !step.done; step = iterator.next()) result.push(convert(step.value));
  return result;
}
// Buffer source conversions (Blink NativeValueTraits<DOMArrayBuffer>,
// <[AllowShared] DOMArrayBufferView> and the typed arrays; Web IDL 3.2.26).
// Brands are the internal slots, read through the intrinsic accessors
// captured here, never through author-reachable prototypes. The bytes cross
// as a copied ArrayBuffer (HostValue::Bytes).
const bufferByteLength = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, 'byteLength').get;
const sharedBufferByteLength = typeof SharedArrayBuffer === 'function'
  ? Object.getOwnPropertyDescriptor(SharedArrayBuffer.prototype, 'byteLength').get : null;
const typedArrayName = Object.getOwnPropertyDescriptor(
  Object.getPrototypeOf(Uint8Array.prototype), Symbol.toStringTag).get;
const dataViewByteLength = Object.getOwnPropertyDescriptor(DataView.prototype, 'byteLength').get;
const isArrayBufferView = ArrayBuffer.isView;
const ByteView = Uint8Array;
const typedArrayConstructors = {Int8Array, Uint8Array, Uint8ClampedArray, Int16Array,
  Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array};
function idlHasSlot(getter, value) {
  if (getter === null || value === null || typeof value !== 'object') return false;
  try { getter.call(value); return true; } catch { return false; }
}
function idlIsBufferSource(value, type) {
  const buffer = idlHasSlot(bufferByteLength, value) || idlHasSlot(sharedBufferByteLength, value);
  if (type === 'ArrayBuffer') return buffer;
  if (type === 'BufferSource') return buffer || isArrayBufferView(value);
  if (type === 'ArrayBufferView') return isArrayBufferView(value);
  if (type === 'DataView') return idlHasSlot(dataViewByteLength, value);
  return isArrayBufferView(value) && typedArrayName.call(value) === type;
}
// A buffer view of a [ViewReference] operation (Crypto.getRandomValues,
// TextEncoder.encodeInto): the brand check, then the view itself crosses
// so the implementation fills it in place.
function idlBufferView(value, type, message) {
  if (!idlIsBufferSource(value, type)) throw new attributeTypeError(message);
  return value;
}
function idlBufferSource(value, type, message) {
  if (!idlIsBufferSource(value, type)) throw new attributeTypeError(message);
  if (!isArrayBufferView(value)) return new ByteView(value).slice().buffer;
  return new ByteView(value.buffer, value.byteOffset, value.byteLength).slice().buffer;
}
// A [PassAsSpan] (TypedArray or sequence<T>) union (WebGL Float32List):
// the typed array itself, or the sequence (an object with @@iterator,
// Web IDL 3.2.20) converted element by element into that typed array.
function idlSpan(value, type, message) {
  if (isArrayBufferView(value) && typedArrayName.call(value) === type)
    return new ByteView(value.buffer, value.byteOffset, value.byteLength).slice().buffer;
  if ((typeof value !== 'object' || value === null) && typeof value !== 'function')
    throw new attributeTypeError(message);
  const method = value[Symbol.iterator];
  if (typeof method !== 'function') throw new attributeTypeError(message);
  const iterator = Reflect.apply(method, value, []);
  const elements = [];
  for (;;) {
    const step = iterator.next();
    if (step.done) break;
    elements.push(+step.value);
  }
  return new typedArrayConstructors[type](elements).buffer;
}
