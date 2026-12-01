(function() {
'use strict';
// performance.idl is generated (webapi_window `performance`): the Window's
// Performance is a wrapper of the Window store. Performance::now is the
// realm global host's native number operation (V8Performance::
// NowOperationCallback: no host dispatch), installed as the operation.
Object.defineProperty(Performance.prototype, 'now',
    {value: __performanceNow, writable: true, enumerable: true, configurable: true});
// Performance.timing ([SameObject] PerformanceTiming): the Window-owned
// PERFORMANCE_TIMING object; the generated timeOrigin getter is the
// receiver check.
{
  const timing = __performanceTiming;
  const checkReceiver = Object.getOwnPropertyDescriptor(Performance.prototype, 'timeOrigin').get;
  const {get} = Object.getOwnPropertyDescriptor({
    get timing() { checkReceiver.call(this); return timing(); }
  }, 'timing');
  Object.defineProperty(Performance.prototype, 'timing', {get, enumerable: true, configurable: true});
}
// The Window's generated members, routed natively: scroll / scrollTo /
// scrollBy and getSelection (webapi_window window.idl), the CSS namespace
// (webapi_css css.idl), DOMException (webapi_dom dom_exception.idl),
// FormDataEvent (webapi_fetch form_data_event.idl), TextEncoder.encodeInto
// and Crypto.getRandomValues ([ViewReference]: the caller's view is filled
// in place).
const scrollInvoke = __domInvoke;
// XMLHttpRequest is generated (webapi_fetch xml_http_request.idl, installed
// at the DOM bootstrap's fetch marker, with its EventHandler attributes). A
// finished load reports its resource timing entry natively.




// The Navigation API interfaces, NavigateEvent.deferPageSwap,
// NavigationDeferPageSwapController and the PopStateEvent / ErrorEvent /
// NavigationCurrentEntryChangeEvent Event subclasses are generated
// (webapi_fetch, the DOM bootstrap's fetch marker). Kept here: NavigateEvent's
// Event-member reads over its native event.
for(const name of ['type','bubbles','cancelable','composed','isTrusted','defaultPrevented','timeStamp'])Object.defineProperty(NavigateEvent.prototype,name,{get(){return scrollInvoke(this,'__navigationEventBase',name);},enumerable:true,configurable:true});
for(const name of ['preventDefault','stopPropagation','stopImmediatePropagation'])Object.defineProperty(NavigateEvent.prototype,name,{value:function(){scrollInvoke(this,name);},writable:true,enumerable:true,configurable:true});
})()
