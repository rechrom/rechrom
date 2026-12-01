(function() {
'use strict';
/*@idl-runtime@*/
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
// CSSStyleSheet, StyleSheet, CSSRuleList, CSSRule and CSSStyleRule are
// generated (webapi_css). CSSStyleSheet::replace resolves around replaceSync until the area creates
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
const datasets = new WeakMap();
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
wrap('addEventListener', EventTarget.prototype.addEventListener);
wrap('removeEventListener', EventTarget.prototype.removeEventListener);
wrap('dispatchEvent', EventTarget.prototype.dispatchEvent);
for (const name of ['addEventListener','removeEventListener','dispatchEvent']) {
  const method = EventTarget.prototype[name];
  wrap('__window_' + name,(...args)=>method.call(globalThis,...args));
}
})()
const fontFaceSetDocuments = new WeakMap(), fontFaceSetReady = new WeakMap();
