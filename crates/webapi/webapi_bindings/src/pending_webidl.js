// Members B2 group 8 left as script, each too large for the group (their
// native halves need host values or Page signals the runtime does not
// carry yet). Spliced after the generated bindings, inside the DOM
// bootstrap's scope (`ComposeDOMBootstrap`); everything else of the former
// dom_webidl.js / window_webidl.js is generated or native.
//
// - WebGL getParameter's VIEWPORT / SCISSOR_BOX / ALIASED_*_RANGE results
//   (Int32Array / Float32Array: no host value carries a typed array),
//   drawBuffers and the non-standard __snapshot.
// - FontFaceSet ready / check / load and document.fonts: the ready
//   promise needs the Page's font-loading completion signal
//   (FontFaceSetDocument::DidLayout), and check / load need face matching.
// - Range.createContextualFragment: Blink's
//   CreateContextualFragmentForInsertion needs a fragment-parsing DOM
//   mutation with a context element.
// - Element.attributes: NamedNodeMap and Attr are not generated.
// - CSSStyleSheet.replace, Document / ShadowRoot adoptedStyleSheets
//   (ObservableArray<CSSStyleSheet>) and document.styleSheets
//   (StyleSheetList is not generated).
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
{
  const fontFaceSetReady = new WeakMap();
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
}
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
Object.defineProperty(CSSStyleSheet.prototype, 'replace', {configurable:true, enumerable:true, writable:true,
  value: function replace(text) {
    requireInterface(this, 'CSSStyleSheet');
    try { this.replaceSync(text); return Promise.resolve(this); }
    catch (error) { return Promise.reject(error); }
  }});
{
  const adoptedStyleSheetsFor = scope => {
    const result=[], count=invoke(scope,'adoptedStyleSheetCount');
    for(let i=0;i<count;i++) result.push(invoke(scope,'__adoptedStyleSheet',i));
    return result;
  };
  const setAdoptedStyleSheets = (scope, value) => {
    const sheets=Array.from(value);
    for(const sheet of sheets)
      idlInterfaceValue(sheet, 'CSSStyleSheet', "Failed to set the 'adoptedStyleSheets' property: Failed to convert value to 'CSSStyleSheet'.");
    idlRaise(invoke(scope,'setAdoptedStyleSheets',...sheets));
  };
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
}
