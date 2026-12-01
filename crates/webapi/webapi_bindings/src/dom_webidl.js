(function() {
'use strict';
const invoke = __domInvoke, install = __domInstall, wrap = __domWrap;
wrap('__callEventHandler',function(callback,event){if(callback.call(this,event)===false)event.preventDefault();});
// v8::JSON::Parse / Stringify: the realm's intrinsic JSON functions,
// captured before author script can replace them (Body.json,
// Response.json, XMLHttpRequest's json response).
wrap('__jsonParse',JSON.parse);
wrap('__jsonStringify',JSON.stringify);
const customElementConstructionStack=[];
function constructHTMLElement(newTarget, activeInterface, tag) {
  const entry = customElementConstructionStack.at(-1);
  if (!entry || entry.constructor !== newTarget)
    throw new TypeError('Direct custom element construction is not supported');
  // HTMLConstructor gets the current new.target.prototype at super(), then
  // consumes the construction-stack entry. Never use prototype identity as
  // the native interface brand and never permit another super() to reuse it.
  let prototype = newTarget.prototype;
  if (prototype === null || (typeof prototype !== 'object' && typeof prototype !== 'function'))
    prototype = activeInterface.prototype;
  if (entry.element === null) throw new TypeError('Custom element already constructed');
  const element = entry.element;
  invoke(element, '__htmlConstructionBrand', tag);
  entry.element = null;
  Object.setPrototypeOf(element, prototype);
  return element;
}
// The interfaces of the areas on generated bindings (webidl_codegen): their
// interface objects, members and prototype registration. They extend the
// interfaces above; the script below extends and completes them.
/*@webidl-generated:events@*/
// MediaQueryList.addListener / removeListener (addDeprecatedListener)
// add and remove a `change` listener through EventTarget's initial members.
wrap('__eventTargetAddListener',EventTarget.prototype.addEventListener);
wrap('__eventTargetRemoveListener',EventTarget.prototype.removeEventListener);
// MouseEvent.fromElement / toElement (mouse_event.cc): not bound, their
// IDL type is a non-nullable Node although Blink returns null outside a
// mouse transition.
Object.defineProperties(MouseEvent.prototype, {
  fromElement: {configurable:true, enumerable:true, get() {
    requireInterface(this, 'MouseEvent');
    return this.type === 'mouseout' || this.type === 'mouseleave' ? this.target : this.relatedTarget;
  }},
  toElement: {configurable:true, enumerable:true, get() {
    requireInterface(this, 'MouseEvent');
    return this.type === 'mouseout' || this.type === 'mouseleave' ? this.relatedTarget : this.target;
  }},
});
/*@webidl-generated:dom@*/
/*@webidl-generated:css@*/
// The html area's generated interfaces: HTMLElement (with its
// GlobalEventHandlers attributes) and its subclasses, ValidityState, the
// Image() / Audio() legacy factory functions.
/*@webidl-generated:html@*/
// The Window-owned platform objects' interfaces (webapi_window), GPU
// (webapi_webgpu, Navigator.gpu) and the fetch area's (webapi_fetch).
/*@webidl-generated:window@*/
/*@webidl-generated:webgpu@*/
/*@webidl-generated:fetch@*/
// fetch() invokes the initial value of Request as constructor with its
// input and init (global_fetch.cc:79-85); the facade starts the load of
// that Request (`__fetchStart`) and returns its promise.
wrap('__fetchRequest',function(input,init){return invoke(globalThis,'__fetchStart',new Request(input,init));});
/*@webidl-generated:canvas@*/
/*@webidl-generated:webgl@*/
// Not bound by the generated WebGL interfaces: getParameter (its VIEWPORT /
// SCISSOR_BOX and ALIASED_*_RANGE results are Int32Array / Float32Array,
// which no host value carries), drawBuffers (a sequence argument) and the
// non-standard __snapshot. The facade answers them through
// webapi_webgl::bindings::CallHostMember.
for (const C of [WebGLRenderingContext, WebGL2RenderingContext]) {
  const name = C.name;
  Object.defineProperty(C.prototype, 'getParameter', {configurable:true, enumerable:true, writable:true, value:function getParameter(pname) {
    requireInterface(this, name);
    pname=pname>>>0;
    const value=invoke(this,'getParameter',pname);
    if (pname===0x0BA2 || pname===0x0C10) return new Int32Array(value);
    if (pname===0x846D || pname===0x846E) return new Float32Array(value);
    return value;
  }});
  Object.defineProperty(C.prototype, '__snapshot', {configurable:true, writable:true, value:function __snapshot() {
    requireInterface(this, name);
    return new Uint8Array(invoke(this,'__snapshot'));
  }});
}
Object.defineProperty(WebGL2RenderingContext.prototype, 'drawBuffers', {configurable:true, enumerable:true, writable:true, value:function drawBuffers(buffers) {
  requireInterface(this, 'WebGL2RenderingContext');
  invoke(this,'drawBuffers',Number(buffers[0]));
}});
// HTMLMediaElement is generated (webapi_html media_element); Rechrom has no
// media pipeline, and play / pause / paused stay script: play() resolves and
// clears the paused flag, pause() sets it.
const mediaPaused = new WeakMap();
Object.defineProperties(HTMLMediaElement.prototype, {
  paused: {configurable:true, enumerable:true, get() {
    requireInterface(this, 'HTMLMediaElement');
    return mediaPaused.get(this) !== false;
  }},
  play: {configurable:true, enumerable:true, writable:true, value: function play() {
    try { requireInterface(this, 'HTMLMediaElement'); } catch (error) { return Promise.reject(error); }
    mediaPaused.set(this, false);
    return Promise.resolve();
  }},
  pause: {configurable:true, enumerable:true, writable:true, value: function pause() {
    requireInterface(this, 'HTMLMediaElement');
    mediaPaused.set(this, true);
  }},
});
Document.prototype.createEvent = function(type) {
  String(type);
  const event = invoke(globalThis, '__eventCreate', 'Uninitialized', '');
  Object.setPrototypeOf(event, Event.prototype);
  event.initCustomEvent = function(name,bubbles,cancelable,detail) { this.initEvent(name,bubbles,cancelable); this.detail=detail; };
  return event;
};
// FontFaceSet (font_face_set.idl) is generated: document.fonts is a native
// EventTarget bound to the Document's FontFaceSet (FontFaceSetDocument::From).
// ready / check / load stay script until the area creates promises and
// matches faces.
Object.defineProperties(FontFaceSet.prototype, {
  ready: {configurable:true, enumerable:true, get() {
    requireInterface(this, 'FontFaceSet');
    const current = fontFaceSetReady.get(this);
    if (current?.loading && this.status === 'loading') return current.promise;
    if (this.status === 'loaded') {
      const ready = Promise.resolve(this);
      fontFaceSetReady.set(this, {promise:ready, loading:false});
      return ready;
    }
    const ready = new Promise(resolve => {
      const poll = () => {
        if (this.status === 'loaded') { resolve(this); return; }
        setTimeout(poll, 10);
      };
      poll();
    });
    fontFaceSetReady.set(this, {promise:ready, loading:true});
    return ready;
  }},
  check: {configurable:true, enumerable:true, writable:true,
    value: function check(font, text = ' ') { requireInterface(this, 'FontFaceSet'); idlDOMString(font); idlDOMString(text); return true; }},
  load: {configurable:true, enumerable:true, writable:true,
    value: function load(font, text = ' ') { requireInterface(this, 'FontFaceSet'); idlDOMString(font); idlDOMString(text); return Promise.resolve([]); }},
});
const documentFontSets = new WeakMap();
Object.defineProperty(Document.prototype, 'fonts', {configurable:true, enumerable:true, get() {
  requireInterface(this, 'Document');
  let fonts = documentFontSets.get(this);
  if (!fonts) {
    fonts = invoke(globalThis, '__eventTargetCreate');
    invoke(this, '__cssFontFaceSetBind', fonts);
    Object.setPrototypeOf(fonts, FontFaceSet.prototype);
    documentFontSets.set(this, fonts);
  }
  return fonts;
}});
function internalsInvoke(target,member,...args){const result=invoke(target,member,...args);popupMethodResult(result);return result;}
class ElementInternals {
  constructor() { throw new TypeError('Illegal constructor'); }
  setFormValue(value, state) {
    const target=internalsTarget(this); internalsInvoke(target,'__internalsBrand');
    if(!arguments.length)throw new TypeError('One argument is required');
    // (File or USVString or FormData)? (element_internals.idl): the native
    // File and FormData wrappers cross as themselves.
    const convert=v=>v===null?null:(hasInterface(v,'File')||hasInterface(v,'FormData'))?v:
      typeof v==='symbol'?(()=>{throw new TypeError('Cannot convert a Symbol value to a string');})():String(v);
    const converted=convert(value);
    if(arguments.length>1)invoke(target,'__internalsSetFormValue',converted,convert(state));
    else invoke(target,'__internalsSetFormValue',converted);
  }
  setValidity(flags, message='', anchor=null) {
    const target=internalsTarget(this); internalsInvoke(target,'__internalsBrand');
    if(!arguments.length)throw new TypeError('One argument is required');
    if(flags!=null&&typeof flags!=='object'&&typeof flags!=='function')throw new TypeError('ValidityStateFlags must be a dictionary');
    let bits=0;
    const names=['valueMissing','typeMismatch','patternMismatch','tooLong','tooShort','rangeUnderflow','rangeOverflow','stepMismatch','badInput','customError'];
    for(const name of [...names].sort())if(flags?.[name])bits|=1<<names.indexOf(name);
    message=attributeDOMString(message);
    if(anchor!==null&&!hasInterface(anchor,'HTMLElement'))throw new TypeError('Validation anchor requires an HTMLElement');
    internalsInvoke(target,'__internalsSetValidity',bits,message,anchor);
  }
  checkValidity() { const target=internalsTarget(this);internalsInvoke(target,'__internalsBrand');return invoke(target,'checkValidity'); }
  reportValidity() { const target=internalsTarget(this);internalsInvoke(target,'__internalsBrand');return invoke(target,'reportValidity'); }
  get form() { return internalsInvoke(internalsTarget(this),'__internalsForm'); }
  get labels() {return internalsInvoke(internalsTarget(this),'__internalsLabels');}
  get willValidate() {const target=internalsTarget(this);internalsInvoke(target,'__internalsBrand');return invoke(target,'__controlValidity','willValidate');}
  get validationMessage() {const target=internalsTarget(this);internalsInvoke(target,'__internalsBrand');return invoke(target,'__controlValidity','validationMessage');}
  get validity() {
    const target=internalsTarget(this);internalsInvoke(target,'__internalsBrand');
    return invoke(target,'__validityState');
  }
  get states() {
    internalsTarget(this);
    let states=internalsStates.get(this);
    if(!states){states=Object.create(CustomStateSet.prototype);customStateTargets.set(states,internalsTarget(this));internalsStates.set(this,states);}
    return states;
  }
  get shadowRoot() {return invoke(internalsTarget(this),'__shadowRootForInternals');}
}
const internalsTargets=new WeakMap(),internalsStates=new WeakMap(),customStateTargets=new WeakMap();
const customStateIterators=new WeakMap();
function internalsTarget(internals){const target=internalsTargets.get(internals);if(!target)throw new TypeError('Illegal invocation');return target;}
function customStateTarget(states){const target=customStateTargets.get(states);if(!target)throw new TypeError('Illegal invocation');return target;}
class CustomStateSet {
  constructor(){throw new TypeError('Illegal constructor');}
  add(state){const target=customStateTarget(this);if(!arguments.length)throw new TypeError('One argument is required');invoke(target,'__internalsStateAdd',attributeDOMString(state));return undefined;}
  delete(state){
    const target=customStateTarget(this);if(!arguments.length)throw new TypeError('One argument is required');
    const index=invoke(target,'__internalsStateDelete',attributeDOMString(state));
    if(index<0)return false;
    const iterators=customStateIterators.get(this);
    if(iterators)for(const ref of iterators){const iterator=ref.deref();if(!iterator)iterators.delete(ref);else if(index<iterator.index)iterator.index--;}
    return true;
  }
  has(state){const target=customStateTarget(this);if(!arguments.length)throw new TypeError('One argument is required');return invoke(target,'__internalsStateHas',attributeDOMString(state));}
  clear(){invoke(customStateTarget(this),'__internalsStateClear');}
  get size(){let size=0;for(const _value of this)size++;return size;}
  values(){
    const target=customStateTarget(this),cursor={index:0,done:false};
    let iterators=customStateIterators.get(this);if(!iterators){iterators=new Set();customStateIterators.set(this,iterators);}
    const reference=new WeakRef(cursor);iterators.add(reference);
    return {next(){if(cursor.done)return {value:undefined,done:true};const value=invoke(target,'__internalsStateAt',cursor.index);if(value===null){cursor.done=true;iterators.delete(reference);return {value:undefined,done:true};}cursor.index++;return {value,done:false};},[Symbol.iterator](){return this;}};
  }
  keys(){return this.values();}
  *entries(){for(const value of this)yield [value,value];}
  forEach(callback,thisArg){if(typeof callback!=='function')throw new TypeError('Callback must be callable');for(const value of this)callback.call(thisArg,value,value,this);}
  [Symbol.iterator](){return this.values();}
}
Object.defineProperty(CustomStateSet.prototype,Symbol.toStringTag,{value:'CustomStateSet',configurable:true});
Object.defineProperty(globalThis,'CustomStateSet',{value:CustomStateSet,writable:true,configurable:true});
for (const [name, cls] of Object.entries({ShadowRoot, ElementInternals})) {
  Object.defineProperty(globalThis, name, {value:cls, writable:true, configurable:true});
  Object.defineProperty(cls.prototype, Symbol.toStringTag, {value:name, configurable:true});
  install(name, cls.prototype);
}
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
  if ((typeof receiver !== 'object' || receiver === null) && typeof receiver !== 'function') return false;
  let branded = interfaceBrands.get(name);
  if (branded?.has(receiver)) return true;
  if (!invoke(globalThis, '__domHasInterface', receiver, name)) return false;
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
function nativeAttribute(cls, member, convert, options = {}) {
  const interfaceName = cls.name;
  const descriptor = {configurable:true, enumerable:true,
    get: invoke(globalThis, '__domCreateGetter', interfaceName, member, !!options.lenient)};
  if (convert) descriptor.set = function(value) {
    // Web IDL checks the receiver before invoking any user conversion hooks.
    if (options.lenient && !hasInterface(this, interfaceName)) return;
    requireInterface(this, interfaceName);
    invoke(this, '__domAttributeSet', interfaceName, member, convert(value), !!options.reactions);
  };
  if (descriptor.set) Object.defineProperty(descriptor.set, 'name', {value:'set ' + member, configurable:true});
  Object.defineProperty(cls.prototype, member, descriptor);
}
// WebIDL runtime of the generated bindings (crates/webapi/webidl_codegen
// emit_js; Blink platform/bindings/idl_member_installer.cc and the
// conversion helpers of bindings/core/v8). Called while the generated
// installation above runs and from its members.
function idlInterface(cls, name, length, global) {
  Object.defineProperty(cls, 'length', {value:length, configurable:true});
  if (global) Object.defineProperty(globalThis, name, {value:cls, writable:true, configurable:true});
  Object.defineProperty(cls.prototype, Symbol.toStringTag, {value:name, configurable:true});
  install(name, cls.prototype);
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
// [LegacyUnforgeable] members are non-configurable. Host wrappers are
// created natively without a script hook, so they stay on the prototype.
function idlAttribute(prototype, interfaceName, member, lenient, setter, unforgeable) {
  const descriptor = {configurable:!unforgeable, enumerable:true,
    get: invoke(globalThis, '__domCreateGetter', interfaceName, member, lenient)};
  if (setter) {
    Object.defineProperty(setter, 'name', {value:'set ' + member, configurable:true});
    descriptor.set = setter;
  }
  Object.defineProperty(prototype, member, descriptor);
}
// An EventHandler attribute (Blink bind_gen attribute.py `is_event_handler`:
// EventTarget::GetAttributeEventListener / SetAttributeEventListener with
// the attribute name minus `on`). The host converts the value (a function
// installs a JSEventHandler, anything else clears it).
function idlEventHandler(target, interfaceName, member, lenient, isGlobal) {
  const type = member.slice(2);
  const get = isGlobal
    ? function() { idlGlobalReceiver(this); return invoke(globalThis, '__eventTargetHandlerGet', type); }
    : function() {
        if (lenient && !hasInterface(this, interfaceName)) return undefined;
        requireInterface(this, interfaceName);
        return invoke(this, '__eventTargetHandlerGet', type);
      };
  const set = isGlobal
    ? function(value) { idlGlobalReceiver(this); invoke(globalThis, '__eventTargetHandlerSet', type, value); }
    : function(value) {
        if (lenient && !hasInterface(this, interfaceName)) return;
        requireInterface(this, interfaceName);
        invoke(this, '__eventTargetHandlerSet', type, value);
      };
  Object.defineProperty(get, 'name', {value:'get ' + member, configurable:true});
  Object.defineProperty(set, 'name', {value:'set ' + member, configurable:true});
  Object.defineProperty(target, member, {configurable:true, enumerable:true, get, set});
}
function idlOperation(target, member, length, method, unforgeable) {
  Object.defineProperties(method, {name:{value:member, configurable:true}, length:{value:length, configurable:true}});
  Object.defineProperty(target, member, {configurable:!unforgeable, enumerable:true, writable:!unforgeable, value:method});
}
// A regular member of the [Global] interface (Window): its receiver is the
// global object itself; an undefined or null this value selects it (Web IDL
// 3.7.6 / 3.7.7 "If thisValue is null or undefined, set O to the realm's
// global object").
function idlGlobalReceiver(receiver) {
  if (receiver != null && receiver !== globalThis) throw new TypeError('Illegal invocation');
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
    const item = invoke(state.target, '__idlIterate', state.index);
    if (item == null) { state.target = null; return {value: undefined, done: true}; }
    state.index++;
    if (!pair) return {value: state.kind === 'key' ? state.index - 1 : state.kind === 'entry' ? [state.index - 1, item] : item, done: false};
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
      const item = invoke(this, '__idlIterate', index);
      if (item == null) return;
      if (pair) Reflect.apply(callback, thisArg, [item[1], item[0], this]);
      else Reflect.apply(callback, thisArg, [item, index, this]);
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
// record (webapi_bindings::dom_exception).
function idlRaise(result) {
  if (result !== null && typeof result === 'object' && typeof result.exceptionName === 'string')
    throw new DOMException(result.message, result.exceptionName);
  return result;
}
function idlDOMString(value) {
  if (typeof value === 'symbol') throw new attributeTypeError('Cannot convert a Symbol value to a string');
  return attributeString(value);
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
Object.defineProperty(ProcessingInstruction.prototype, 'sheet', {configurable:true, enumerable:true,
  get() { requireInterface(this, 'ProcessingInstruction'); return null; }});
nativeAttribute(ShadowRoot, 'innerHTML', nullToEmptyString, {reactions:true});
for (const member of ['activeElement','fullscreenEnabled','fullscreen','fullscreenElement'])
  nativeAttribute(Document, member);
// Fullscreen's change and error events (fullscreen.cc:522-542 FireEvent:
// bubbles and composed, at the element when it is connected, else at its
// document), fired by the facade's Window task before it settles
// requestFullscreen / exitFullscreen's promise.
{
  const dispatch = EventTarget.prototype.dispatchEvent, FullscreenEvent = Event;
  const connected = Object.getOwnPropertyDescriptor(Node.prototype, 'isConnected').get;
  const ownerDocument = Object.getOwnPropertyDescriptor(Node.prototype, 'ownerDocument').get;
  wrap('__fireFullscreenEvent', function(element, type) {
    const target = Reflect.apply(connected, element, []) ? element : Reflect.apply(ownerDocument, element, []);
    Reflect.apply(dispatch, target, [new FullscreenEvent(type, {bubbles: true, composed: true})]);
  });
}
globalThis.__domUpgradeCustomElement=function(element,constructor){
  customElementConstructionStack.push({element, constructor});
  try {
    const result=Reflect.construct(constructor,[],constructor);
    if(result!==element)throw new TypeError('Custom element constructor returned another object');
  } finally { customElementConstructionStack.pop(); }
  return element;
};
const elementInternals=new WeakMap();
function popupMethodResult(result){if(result&&result.exceptionName)throw new DOMException(result.message,result.exceptionName);}
HTMLElement.prototype.attachInternals=function() {
  requireInterface(this,'HTMLElement');internalsInvoke(this,'__internalsAttach');
  const internals=Object.create(ElementInternals.prototype);
  internalsTargets.set(internals,this);
  elementInternals.set(this,internals); return internals;
};
// The Trusted Types interfaces are generated (webapi_fetch, `fetch` marker).
// execCommand's union conversion keeps this DOMString helper.
function trustedTypesString(value) {
  if (typeof value === 'symbol') throw new attributeTypeError('Cannot convert a Symbol value to a string');
  return attributeString(value);
}
Object.defineProperty(globalThis, 'trustedTypes', {get() { return invoke(document, '__trustedTypesFactory'); }, enumerable:true, configurable:true});
function documentEditorCommand(document, member, command, value) {
  const result = invoke(document, member, command, value);
  if (result && result.exceptionName) throw new DOMException(result.message, result.exceptionName);
  return result;
}
Document.prototype.execCommand = function(command, showUI = false, value = null) {
  invoke(this, '__editorCommandBrand');
  if (!arguments.length) throw new attributeTypeError('1 argument required');
  command = trustedTypesString(command);
  const union = arguments.length < 3 || value == null ? null : invoke(globalThis, '__trustedTypesIsHTML', value) ? value : trustedTypesString(value);
  return documentEditorCommand(this, 'execCommand', command, union);
};
// Range is generated (webapi_dom idl/range.idl); createContextualFragment is
// still script over its members (it needs the fragment parser).
Range.prototype.createContextualFragment = function createContextualFragment(markup) {
  requireInterface(this, 'Range');
  const start=this.startContainer;
  const document=start?.ownerDocument||globalThis.document;
  const context=start?.nodeType===1?start:(start?.parentElement||document.body||document.documentElement);
  const container=document.createElement(context?.tagName?.toLowerCase()||'body');
  container.innerHTML=String(markup);
  const fragment=document.createDocumentFragment();
  while(container.firstChild)fragment.appendChild(container.firstChild);
  return fragment;
};
// InputEventInit.targetRanges: the generated StaticRange's boundaries,
// read through the native getters.
function staticRangeBoundaries(range) {
  requireInterface(range, 'StaticRange');
  const get = (prototype, name) => Reflect.apply(Object.getOwnPropertyDescriptor(prototype, name).get, range, []);
  return [get(NodeRange.prototype, 'startContainer'), get(AbstractRange.prototype, 'startOffset'),
          get(NodeRange.prototype, 'endContainer'), get(AbstractRange.prototype, 'endOffset')];
}
class InputDeviceCapabilities {
  constructor(options = {}) {
    return invoke(globalThis,'__inputDataTransferCapabilitiesCreate',!!options?.firesTouchEvents);
  }
  get firesTouchEvents() { return invoke(this,'__inputDataTransferCapabilitiesTouch'); }
}
Object.defineProperty(InputDeviceCapabilities.prototype,Symbol.toStringTag,{value:'InputDeviceCapabilities',configurable:true});
globalThis.InputDeviceCapabilities=InputDeviceCapabilities;
install('InputDeviceCapabilities',InputDeviceCapabilities.prototype);
// A thin IDL wrapper over the native clipboard owner retained by InputEvent.
class DataTransfer {
  constructor() { return invoke(globalThis, '__inputDataTransferCreate'); }
  get dropEffect() { return invoke(this, '__inputDataTransferAttribute', 'dropEffect'); }
  set dropEffect(value) { invoke(this, '__inputDataTransferSetAttribute', 'dropEffect', String(value)); }
  get effectAllowed() { return invoke(this, '__inputDataTransferAttribute', 'effectAllowed'); }
  set effectAllowed(value) { invoke(this, '__inputDataTransferSetAttribute', 'effectAllowed', String(value)); }
  get types() {
    const cached=invoke(this,'__inputDataTransferTypesCached');
    if (cached!==undefined) return cached;
    const types=Object.freeze(Array.from(invoke(this,'__inputDataTransferAttribute','types')));
    return invoke(this,'__inputDataTransferTypesRemember',types);
  }
  get items() { return invoke(this,'__inputDataTransferAttribute','items'); }
  get files() { return invoke(this,'__inputDataTransferAttribute','files'); }
  setDragImage(image,x,y) {
    invoke(this,'__inputDataTransferBrand');
    if (arguments.length<3) throw new TypeError('Three arguments are required');
    return invoke(this,'__inputDataTransferSetDragImage',image,(+x)|0,(+y)|0);
  }
  getData(format) { return invoke(this, '__inputDataTransferGetData', String(format)); }
  setData(format, data) { invoke(this, '__inputDataTransferSetData', String(format), String(data)); }
  clearData(format) { if (format === undefined) invoke(this, '__inputDataTransferClearData'); else invoke(this, '__inputDataTransferClearData', String(format)); }
}
Object.defineProperty(DataTransfer.prototype, Symbol.toStringTag, {value:'DataTransfer', configurable:true});
globalThis.DataTransfer=DataTransfer;
install('DataTransfer', DataTransfer.prototype);
class DataTransferItemList {
  constructor() { throw new TypeError('Illegal constructor'); }
  get length() { return invoke(this,'__inputDataTransferListLength'); }
  add(data,type) {
    invoke(this,'__inputDataTransferListBrand');
    if (arguments.length===0) throw new TypeError('One argument is required');
    if (arguments.length===1) return invoke(this,'__inputDataTransferListAddFile',data);
    return invoke(this,'__inputDataTransferListAdd',String(data),String(type));
  }
  remove(index) {
    invoke(this,'__inputDataTransferListBrand');
    if (arguments.length===0) throw new TypeError('One argument is required');
    return invoke(this,'__inputDataTransferListRemove',(+index)>>>0);
  }
  clear() { return invoke(this,'__inputDataTransferListClear'); }
  *[Symbol.iterator]() { for(let i=0;i<this.length;++i) yield this[i]; }
}
class DataTransferItem {
  constructor() { throw new TypeError('Illegal constructor'); }
  get kind() { return invoke(this,'__inputDataTransferItemKind'); }
  get type() { return invoke(this,'__inputDataTransferItemType'); }
  getAsFile() { return invoke(this,'__inputDataTransferItemFile'); }
  getAsString(callback) {
    if(arguments.length===0) throw new TypeError('One argument is required');
    if(callback!=null && typeof callback!=='function') throw new TypeError('Callback must be callable');
    return invoke(this,'__inputDataTransferItemString',callback??null);
  }
}
class FileList {
  constructor() { throw new TypeError('Illegal constructor'); }
  get length() { return invoke(this,'__inputDataTransferListLength'); }
  item(index) {
    if(arguments.length===0) throw new TypeError('One argument is required');
    return invoke(this,'__inputDataTransferFileListItem',(+index)>>>0);
  }
  *[Symbol.iterator]() { for(let i=0;i<this.length;++i) yield this.item(i); }
}
for(const [name,constructor] of [['DataTransferItemList',DataTransferItemList],['DataTransferItem',DataTransferItem],['FileList',FileList]]) {
  Object.defineProperty(constructor.prototype,Symbol.toStringTag,{value:name,configurable:true});
  globalThis[name]=constructor;
  install(name,constructor.prototype);
}
class InputEvent extends UIEvent {
  constructor(type, options = {}) {
    type=String(type);
    if (options == null) options = {};
    // Returning the canonical native wrapper does not require constructing a
    // temporary JS UIEvent or copying its fields onto the real event owner.
    const bubbles=!!options.bubbles, cancelable=!!options.cancelable, composed=!!options.composed;
    const detailValue=options.detail;
    const detail=detailValue===undefined?0:(+detailValue)|0;
    const capabilitiesValue=options.sourceCapabilities;
    const sourceCapabilities=capabilitiesValue==null?null:capabilitiesValue;
    if(sourceCapabilities!==null) invoke(sourceCapabilities,'__inputDataTransferCapabilitiesBrand');
    const viewValue=options.view;
    const view=viewValue==null?null:viewValue;
    const nativeView=view===null?null:invoke(globalThis,'__inputEventConvertView',view);
    const dataValue=options.data;
    const data=dataValue==null?null:String(dataValue);
    const transferValue=options.dataTransfer;
    const dataTransfer=transferValue==null?null:transferValue;
    if (dataTransfer!==null) invoke(dataTransfer,'__inputDataTransferBrand');
    const inputTypeValue=options.inputType;
    const inputType=inputTypeValue===undefined?'':String(inputTypeValue);
    const isComposing=!!options.isComposing;
    const ranges=[];
    for (const range of options.targetRanges ?? []) ranges.push(...staticRangeBoundaries(range));
    return invoke(globalThis,'__inputEventCreate',type,bubbles,cancelable,composed,nativeView,detail,sourceCapabilities,inputType,data,dataTransfer,isComposing,...ranges);
  }
  get view() { return invoke(this,'__inputEventAttribute','view'); }
  get detail() { return invoke(this,'__inputEventAttribute','detail'); }
  get sourceCapabilities() { return invoke(this,'__inputEventAttribute','sourceCapabilities'); }
  get data() { return invoke(this,'__inputEventAttribute','data'); }
  get dataTransfer() { return invoke(this,'__inputEventAttribute','dataTransfer'); }
  get inputType() { return invoke(this,'__inputEventAttribute','inputType'); }
  get isComposing() { return invoke(this,'__inputEventAttribute','isComposing'); }
  getTargetRanges() { return Array.from(invoke(this,'__inputEventTargetRanges'), init => new StaticRange(init)); }
}
Object.defineProperty(InputEvent.prototype, Symbol.toStringTag, {value:'InputEvent', configurable:true});
globalThis.InputEvent=InputEvent;
install('InputEvent',InputEvent.prototype);
const NodeFilter=Object.freeze({
  FILTER_ACCEPT:1,FILTER_REJECT:2,FILTER_SKIP:3,
  SHOW_ALL:0xffffffff,SHOW_ELEMENT:1,SHOW_ATTRIBUTE:2,SHOW_TEXT:4,
  SHOW_CDATA_SECTION:8,SHOW_ENTITY_REFERENCE:16,SHOW_ENTITY:32,
  SHOW_PROCESSING_INSTRUCTION:64,SHOW_COMMENT:128,SHOW_DOCUMENT:256,
  SHOW_DOCUMENT_TYPE:512,SHOW_DOCUMENT_FRAGMENT:1024,SHOW_NOTATION:2048
});
// node_filter.idl is a callback interface with constants; the generator
// binds it only as an argument type, so its interface object stays here.
Object.defineProperty(globalThis,'NodeFilter',{value:NodeFilter,writable:true,configurable:true});
Object.defineProperty(Element.prototype,'attributes',{get(){
  const raw=invoke(this,'attributeList'),result=[];
  for(let i=0;i<raw.length;i++){
    const attribute=raw[i];
    result.push(attribute);
    Object.defineProperty(result,attribute.name,{value:attribute,enumerable:false,configurable:true});
  }
  Object.defineProperties(result,{
    item:{value:index=>result[index]||null},
    getNamedItem:{value:name=>result.find(attribute=>attribute.name===String(name))||null}
  });
  return result;
}});
// CSSStyleSheet, StyleSheet, CSSRuleList and CSSRule are generated
// (webapi_css); their objects are native wrappers. css_style_rule.idl is not
// bound yet: a sheet's rules are CSSRule wrappers with this prototype.
class CSSStyleRule extends CSSRule {
  get selectorText() {
    requireInterface(this, 'CSSRule');
    const text = this.cssText;
    return text.slice(0, text.indexOf('{')).trim();
  }
}
idlInterface(CSSStyleRule, 'CSSStyleRule', 0, true);
// CSSStyleSheet::replace resolves around replaceSync until the area creates
// promises.
Object.defineProperty(CSSStyleSheet.prototype, 'replace', {configurable:true, enumerable:true, writable:true,
  value: function replace(text) {
    requireInterface(this, 'CSSStyleSheet');
    try { this.replaceSync(text); return Promise.resolve(this); }
    catch (error) { return Promise.reject(error); }
  }});
function adoptedStyleSheetsFor(scope) {
  const result=[], count=invoke(scope,'adoptedStyleSheetCount');
  for(let i=0;i<count;i++) result.push(invoke(scope,'__adoptedStyleSheet',i));
  return result;
}
// FrozenArray<CSSStyleSheet> conversion; the host checks that each sheet is
// constructed for this document.
function setAdoptedStyleSheets(scope, value) {
  const sheets=Array.from(value);
  for(const sheet of sheets)
    idlInterfaceValue(sheet, 'CSSStyleSheet', "Failed to set the 'adoptedStyleSheets' property: Failed to convert value to 'CSSStyleSheet'.");
  idlRaise(invoke(scope,'setAdoptedStyleSheets',...sheets));
}
for(const prototype of [Document.prototype,ShadowRoot.prototype]) Object.defineProperty(prototype,'adoptedStyleSheets',{
  configurable:true,enumerable:true,get(){return adoptedStyleSheetsFor(this)},set(value){setAdoptedStyleSheets(this,value)}
});
const sheetLists = new WeakMap();
Object.defineProperty(Document.prototype, 'styleSheets', {get() {
  if(!sheetLists.has(this)) {
    const document=this;
    const list=new Proxy({}, {get(_, key) {
      const count=invoke(document,'stylesheetCount');
      if(key==='length')return count;
      if(key===Symbol.iterator)return function*(){for(let i=0;i<count;i++)yield list[i];};
      if(key==='item')return index=>list[index]||null;
      if(/^\d+$/.test(String(key)) && Number(key)<count)return invoke(document,'__styleSheet',Number(key));
    }});sheetLists.set(this,list);
  }return sheetLists.get(this);
}});
Object.defineProperty(HTMLElement.prototype,'sheet',{get(){
  if(!['STYLE','LINK'].includes(this.tagName))return undefined;
  return [...this.ownerDocument.styleSheets].find(sheet=>sheet.ownerNode===this)||null;
}});
const datasets = new WeakMap(), styles = new WeakMap();
const dataName = key => 'data-' + key.replace(/[A-Z]/g, c => '-' + c.toLowerCase());
const datasetDescriptor = {get() {
  if (!datasets.has(this)) { const node = this; datasets.set(this, new Proxy({}, {
    get(_, key) { if (typeof key !== 'string') return undefined; return node.getAttribute(dataName(key)) ?? undefined; },
    set(_, key, value) { node.setAttribute(dataName(key), String(value)); return true; },
    deleteProperty(_, key) { node.removeAttribute(dataName(key)); return true; },
    has(_, key) { return node.hasAttribute(dataName(key)); }
  })); } return datasets.get(this);
}};
// HTMLOrSVGElement supplies dataset to both element families in Chromium.
Object.defineProperty(HTMLElement.prototype, 'dataset', datasetDescriptor);
Object.defineProperty(SVGElement.prototype, 'dataset', datasetDescriptor);
const styleDeclarationPrototype = CSSStyleDeclaration.prototype;
// ElementCSSInlineStyle::style returns the element's one retained
// InlineCSSStyleDeclaration (element.cc EnsureElementRareData().
// EnsureInlineCSSStyleDeclaration): created once. element_css_inline_style.idl
// declares it `[SameObject, PerWorldBindings, PutForwards=cssText]`; the
// generated getter keeps that one wrapper in a V8 private property of the
// holder, so a repeated read is one engine property load. A class private
// field stamped on the holder (the return-override base) is the
// script-unobservable QuickJS equivalent; a holder that cannot take the
// field (non-extensible) keeps the declaration in the side table instead.
function sameObjectHolder(holder) { return holder; }
class InlineStyleSlot extends sameObjectHolder {
  #style;
  constructor(holder, declaration) { super(holder); this.#style = declaration; }
  static style() {
    if (typeof this === 'object' && this !== null && #style in this) return this.#style;
    const existing = styles.get(this);
    if (existing !== undefined) return existing;
    const declaration = invoke(this, '__cssStyleDeclarationCreate', styleDeclarationPrototype);
    try { new InlineStyleSlot(this, declaration); } catch {}
    if (!(#style in this)) styles.set(this, declaration);
    return declaration;
  }
}
const inlineStyleGetter = InlineStyleSlot.style;
Object.defineProperty(inlineStyleGetter, 'name', {value: 'get style', configurable: true});
// [PutForwards=cssText]: assigning element.style sets style.cssText.
Object.defineProperty(Element.prototype, 'style', {get: inlineStyleGetter,
  set(value) {
    requireInterface(this, 'Element');
    const style = this.style;
    if (style === null || (typeof style !== 'object' && typeof style !== 'function')) throw new TypeError('Illegal invocation');
    Reflect.set(style, 'cssText', value);
  }});
// Window::getComputedStyle (local_dom_window.cc): the element's
// CSSComputedStyleDeclaration, a native wrapper with the named-property
// interceptor.
const computedStyles = new WeakMap();
globalThis.getComputedStyle = function getComputedStyle(element, pseudoElement) {
  idlArity(arguments.length, 1, "Failed to execute 'getComputedStyle' on 'Window': ");
  idlInterfaceValue(element, 'Element', "Failed to execute 'getComputedStyle' on 'Window': parameter 1 is not of type 'Element'.");
  let declaration = computedStyles.get(element);
  if (declaration === undefined) {
    declaration = invoke(element, '__cssComputedStyleCreate', styleDeclarationPrototype);
    computedStyles.set(element, declaration);
  }
  return declaration;
};
wrap('addEventListener', EventTarget.prototype.addEventListener);
wrap('removeEventListener', EventTarget.prototype.removeEventListener);
wrap('dispatchEvent', EventTarget.prototype.dispatchEvent);
for (const name of ['addEventListener','removeEventListener','dispatchEvent']) {
  const method = EventTarget.prototype[name];
  wrap('__window_' + name,(...args)=>method.call(globalThis,...args));
}
})()
const fontFaceSetDocuments = new WeakMap(), fontFaceSetReady = new WeakMap();
