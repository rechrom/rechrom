# `webapi`: WebApiEngine

`webapi` is the WebAPI side engine (AGENTS.md 1.4 `javascript` / `webapi`).
Each Page window owns one `WebApiEngine`
(`crates/webapi/webapi/src/web_api_engine.rs`). It is the facade: the one
object Page creates and hands to the JavaScript runtime, and the owner of
every host-binding object of that window.

- Input: Page's `WebApiMutation` values (URL, viewport, media preferences,
  BeginFrame source, ready state) and host calls from the runtime.
- Output: script-visible values returned to the runtime, and
  `WebApiEffect` values (`DocumentMutation`, `Navigate`, `AnimationTick`)
  emitted to Page the moment they happen.
- The runtime sees the engine only through `javascript`'s host traits
  (`JavaScriptHostBindings`, `JavaScriptHostRuntime`): the realm global host
  (`WebApiEngine::RealmGlobalHost`, today the Window bindings) and the
  host-object namespace host (installed by
  `BindInitialHostObjectNamespace`, today the DOM bindings). `javascript`
  names no `webapi` type.

The engine owns no rendering lifecycle, Layout, Paint, thread, clock loop or
presentation.

## Target layout

Phase R (structural, no behaviour change) moves the bindings into this
layout. Packages not listed as existing are targets.

```text
crates/webapi/
  webapi/                 facade: WebApiEngine, WebApiMutation/WebApiEffect  (exists)
  webapi_bindings/        WebIDL plumbing: host-call dispatch, wrappers,
                          bootstrap sources, value conversion  (exists)
  webapi_dom/             Node, Element, Document, ranges, mutation observers  (exists)
  webapi_events/          Event, EventTarget, listener records  (exists)
  webapi_html/            HTML element interfaces, forms, form validation
                          (exists)
  webapi_css/             CSSOM, computed style, media queries
  webapi_css/             CSSOM, computed style, style sheets, SelectorQuery,
                          FontFaceSet  (exists)
  webapi_window/          Window, Location, History, timers, rAF, performance
                          (exists)
  webapi_fetch/           fetch, XMLHttpRequest, AbortSignal, Navigation API,
                          Trusted Types  (exists)
  webapi_canvas/          HTMLCanvasElement, CanvasRenderingContext2D bindings
                          (exists)
  webapi_webgl/           WebGL bindings  (exists)
  webapi_webgpu/          WebGPU bindings  (exists, empty)
  value roots:            fileapi, intersection_observer, resize_observer
                          (exist; WebGL/WebGPU API state lives in crates/gpu)
```

### Status

- `webapi_bindings` (wave R1): the JS <-> IDL runtime layer with no engine
  access (Blink bindings/core/v8 helpers). It holds the bootstrap WebIDL
  sources (`bootstrap`; `webapi::DOMBootstrapSource` and
  `webapi::WindowBootstrapSource` re-export them), HostResult builders
  (`host_result`), argument readers (`arguments`), DOMString conversion
  (`idl_conversion`), typed-array element readers (`typed_array`),
  DOMException throw records (`dom_exception`) and cross-namespace
  native-object reference access (`native_reference`), and the WHATWG URL
  record (`url_record`) shared by Location/History and URL. It depends only
  on `javascript` (and the `url` crate). Helpers that read DOM, host-graph or
  event state (the DOMException native record, collections' wrapper
  identity) stay in the facade until their area package exists.
- `webapi_window` (wave R2): Blink core/frame's LocalDOMWindow members on
  the existing host-call glue. `location` (Location attributes,
  Location::SetLocation, History's same-origin URL update), `navigator`
  (Navigator, its empty plugin arrays, Screen), `viewport` (inner/outer
  size, devicePixelRatio, media preferences, matchMedia), `viewport_scroll`
  (CSSOM View's Window scroll conversion), `timers` (DOMTimer),
  `scripted_animation` (ScriptedAnimationController /
  FrameRequestCallbackCollection), `task_queue` (the Window host task
  source), `performance` (WindowPerformanceTiming, Event Timing records) and
  `window_objects` (the Window-owned host object ids). `doors` holds its
  backward edges to Page: `LocationNavigation` / `LocationNavigator`, the
  `AnimationTick`, the `TaskRegistrationFlusher` and the viewport scroll
  read/write doors installed through `DOMBindingsHost`. The facade keeps
  `WindowJavaScriptBindings` (realm global host, member dispatch, DOM
  fallback), the Window task turn (`RunTaskTurn`,
  `RunAnimationFrameCallbacks`) that selects between the area's task
  sources and the network source (whose loader is
  `webapi_fetch::xml_http_request`), the URL records and
  structuredClone/queueMicrotask/reportError forwarding to the runtime.
  `webapi::window_bindings::{WindowPerformanceTiming, LocationNavigation}`
  and `webapi::dom_bindings::{ViewportScrollState, ViewportScrollBehavior}`
  re-export the area's types.
- `webapi_events` (wave R2): the Web IDL side of Blink core/dom/events and
  core/events over the translated Events and EventTargets of
  `interaction::dispatch`. It holds the Event wrapper table and its trace
  edges (`bound_events`), the standalone Event clock (`event_clock`), the
  EventTarget listener records, their EventTarget hosts, the realm's
  `DOMEventListenerInterest` (`event_listeners`), JSBasedEventListener
  invocation (`event_listener_invocation`), the document lifecycle Events
  (`lifecycle_event`), the Event / UIEvent / MouseEvent constructors,
  initializers and native member reads (`script_event`) and the InputEvent
  constructor, attributes and target ranges (`input_event`). It depends on
  `webapi_bindings`, `dom` and the `interaction` facade (whose `dispatch` is
  interaction_event_dispatch and whose `core` holds
  interaction_event_handling's EventHandlerRegistry). The facade implements
  its two ports: `script_event::ScriptEventHost` (Window view, DataTransfer
  and InputDeviceCapabilities wrappers, dispatch-target resolver, Event
  wrapper ids, host graph) and `event_listeners::ListenerBindingGraph` (the
  host graph's listener edges and AbortSignal algorithms). The facade keeps
  the dispatch entry points (`DispatchEventListeners*`,
  `PrepareSyntheticDispatch`, the binding-state members of `GetBoundEvent`),
  the add/removeEventListener and event-handler attribute glue, the
  listener-target table, DataTransfer.setDragImage and the AbortSignal /
  DataTransfer / InputDeviceCapabilities native objects (`abort_signals`).
- `webapi_fetch` (wave R2): Blink core/fetch, core/xmlhttprequest,
  core/dom/abort_{controller,signal}, the Navigation API and History
  bindings (core/navigation_api, core/frame/history) and Trusted Types.
  It holds the XMLHttpRequest / fetch() request loader
  (`xml_http_request`; the Window keeps its networking task), the
  AbortController / AbortSignal operations (`abort_signal`), the
  Navigation / History projection and the Window's Navigation and History
  owners (`navigation`), the Trusted Types brands, policies and
  per-world factories (`trusted_types`) and the native script values
  wrappers retain (`script_value`). It borrows the facade's native
  wrapper store through `wrapper_store::FetchBindingsHost`; the Page's
  AbortSignal timeout task runner and the XHR transport are its `doors`.
  The facade keeps the `__abort*` / `__navigation*` / `__trustedTypes*`
  / `__request*` dispatch, the wrapper store, the EventTarget glue and
  the Navigation ScriptInvocation.
- `webapi_dom` (wave R2): Blink core/dom native implementations, on the
  existing glue (no codegen yet). It holds the Node / CharacterData /
  ProcessingInstruction attribute reads (`node`), the Element (`element`)
  and Document (`document`) attribute reads, NodeList / HTMLCollection
  membership and its arena-revision cache (`collections`), markup
  serialization for innerHTML / outerHTML (`serialization`), the DOM
  exception-kind mapping (`dom_exception`), Element geometry and used
  metrics (`geometry`), MutationObserverAgentData
  (`mutation_observers`, `DOMNativeMutationObservers`), the Node / Element
  / Document / ShadowRoot setters and methods (`operations` dispatching
  into `node`, `element`, `document`: textContent / data / nodeValue /
  innerHTML / id / className setters, cloneNode, appendChild /
  insertBefore / removeChild, contains, isEqualNode, the getAttribute /
  setAttribute family, attachShadow, importNode, the create* factories,
  getElementById), the NamedNodeMap Attr records
  (`element::AttrRecords`) and the Range operations (`range`). An
  operation answers with the one `DOMMutation` to apply and its result;
  the facade releases its document borrow and `operations::Run` hands the
  mutation to the facade's emitter (Page applies it through
  `dom::document_mutation::ApplyDOMMutationInTurn`). TreeWalker /
  NodeIterator, DOMTokenList, replaceChild and toggleAttribute are
  bootstrap WebIDL script over these natives. Its Page callbacks
  are the geometry/style doors in `doors` (UpdateStyleForNode,
  ReadElementGeometry, ReadUsedMetric, WriteElementScroll: Page runs
  UpdateStyleAndLayoutForNode and answers with foundation values), which
  `DOMBindingsHost` carries. It depends on `webapi_bindings`,
  `javascript`, `dom`, `foundation` and `browser_tracing`. The facade
  keeps the host-call dispatch (`DOMJavaScriptBindings::get` / `set` /
  `call`) and the mutation emitter, collection and Attr record wrapper ids
  and the live-collection table, the selector-query entry glue over the
  CSS area's selector queries, the Range wrapper and the Selection host
  (interaction's ScriptNativeObject and FrameSelection), Document.hasFocus
  (its focus door), the slot and custom-element glue, activeElement and
  currentScript, and roots MutationRecord nodes in its host graph through
  `webapi_dom::mutation_observers::HostObjectRooting`.
- `webapi_canvas` (wave R2): the script face of Blink core/html/canvas and
  modules/canvas over the `canvas` engine facade. It holds HTMLCanvasElement
  width/height reflection (attribute parse, IDL getter, unsigned long setter
  conversion and the content-attribute `DOMMutation`) and getContext()
  argument conversion (`html_canvas_element`). The 2D context,
  Path2D and ImageData have no script binding yet (getContext('2d') stays
  null); they belong here when bound. It depends on `webapi_bindings`,
  `javascript`, `dom` and `canvas`.
- `webapi_webgl` (wave R2): the script face of Blink modules/webgl over the
  `webgl` (gpu) engine facade. It holds the realm's WebGL context wrapper
  table and getContext()'s WebGL branch, behind its `webgl_vertical_slice`
  feature (`context_table`; `webapi/webgl_vertical_slice` forwards to it),
  and the WebGLRenderingContext method / attribute conversion with
  typed-array arguments read through `webapi_bindings::typed_array`
  (`rendering_context`). It depends on `webapi_bindings`, `javascript`,
  `webgl` and `canvas`.
- `webapi_webgpu` (wave R2): empty, reserved for Blink modules/webgpu over
  `crates/gpu/webgpu`. Exposing `navigator.gpu` would change feature
  detection, so nothing is bound yet.
- The facade keeps the canvas and WebGL host-call dispatch
  (`DOMJavaScriptBindings::call` routes `__canvasDimension`,
  `__canvasSetDimension` and `getContext` to `webapi_canvas` and the WebGL
  context's members to `webapi_webgl`), the cross-area getContext wiring
  (canvas request -> WebGL context table), emitting the dimension mutation,
  the WebGL prototype lookup, the Page's `CanvasDirtyHandler` and
  `SnapshotCanvasPaintResources`. The HTMLCanvasElement / WebGL WebIDL
  classes stay in `webapi_bindings`' bootstrap sources.
- `webapi_html` (wave R2): Blink core/html native implementations on the
  existing glue. It holds the HTMLImageElement reads (`image`), the form
  control value / checked / indeterminate / option selected reads and
  writes (`forms`, returning the `DOMMutation` the facade emits), the
  constraint-validation bindings and the UA pattern engine
  (`form_validation`; `webapi::form_validation` re-exports it), the
  HTMLDialogElement showModal / close and popover mutations (`dialog`),
  the CloseWatcher bindings (`close_watcher`, over the facade's wrapper
  store lent as `CloseWatcherBindings`) and the FormData operations
  (`form_data`, over the File wrappers lent as `FormDataBindings`). Its
  Page callbacks are the `doors`: `FocusChangeHandler` (focus / blur),
  `FormValidationHandler` (checkValidity / reportValidity),
  `SubmitFormHandler` (submit / requestSubmit), `FormDataConstructor`
  (FormData(form, submitter)) and `CloseWatcherHost` (the document's
  CloseWatcher stack); `webapi::dom_bindings` re-exports them. It depends
  on `webapi_bindings`, `javascript`, `dom`, `interaction` (core/html
  forms, validation, CloseWatcher and fileapi values) and `foundation`.
  The facade keeps the host-call dispatch, the `PrepareInvocation`
  continuations that call the doors, the `__formElements` collection, the
  wrapper store with its File wrappers and FormData / FormDataEvent
  construction, ElementInternals, the DOMException mapping of dialog /
  popover failures and the InputEvent DataTransfer projection (Blink
  core/clipboard, not core/html).
- `webapi_css` (wave R2): Blink core/css native implementations, on the
  existing glue. It holds CSSComputedStyleDeclaration's property
  serialization for getComputedStyle (`computed_style`), the inline
  CSSStyleDeclaration (`css_style_declaration`: CssPropertyInfo /
  ParseCSSPropertyID, the V8 named/indexed interceptor resolution,
  getPropertyValue and SetPropertyInternal, which returns the
  InlineStyleChanged `DOMMutation` for the facade to emit),
  CSSStyleSheet / CSSRuleList / document.styleSheets / adoptedStyleSheets
  (`style_sheet`), CSS.supports (`css_namespace`), FontFaceSet status
  (`font_face_set`), SelectorQuery for querySelector / querySelectorAll /
  matches / closest (`selector_query`) and the CSS declaration parse of a
  sampled Web Animations effect (`animation_sample`; the Animation /
  KeyframeEffect bindings stay bootstrap script in `webapi_bindings`).
  Its Page callbacks are the doors in `doors` (UpdateStyleForNode and
  ReadUsedMetric, the same callback types as `webapi_dom`'s, plus
  InvalidateStyle, EmitStyleSheet, SampleAnimation, ReadFontLoading),
  which `DOMBindingsHost` carries. It depends on `webapi_bindings`,
  `javascript`, `dom`, `cssom`, `style`, `css_parser` and value roots.
  The facade keeps the host-call dispatch, the per-Document
  `PersistentSelectorService` owner and the static NodeList wrapper of
  querySelectorAll, the selector-query snapshot collection kind, the
  CSSStyleDeclaration wrapper creation (`__cssStyleDeclarationCreate`) and
  the CSSOM world value, and the DOM mutation emitter. matchMedia /
  MediaQueryList stays in `webapi_window::viewport`.

## Rules

- **`webapi_bindings` names no engine.** It depends only on `javascript`
  and value roots; anything needing `dom`, `style`, `layout`, `paint` or
  `interaction` belongs in an area package or the facade.

- **Areas never call areas.** An area package (`webapi_dom`, `_events`,
  `_html`, `_css`, `_window`, `_fetch`, `_canvas`, `_webgl`, `_webgpu`)
  depends on `webapi_bindings`, value roots and its direct upstream engines,
  never on another area. Shared needs move to `webapi_bindings` or a value
  root; cross-area wiring happens in the facade (guard:
  `tools/crate_ladder` `webapi_areas_never_name_areas`).
- **Direct upstream access.** An area reads and mutates its upstream engine
  (`dom`, `cssom`, `style`, `layout`, `interaction`, loader transports)
  directly through that engine's public interface, as Blink bindings call
  core objects. No adapter layer mirrors an upstream object model.
- **Doors only for backward edges.** Work that needs Page (navigation,
  animation ticks, document-lifecycle effects) leaves as a typed
  `WebApiEffect` or through a narrow injected door owned by the facade
  (`DOMBindingsHost`, the XHR transport). No callback reaches back into Page
  state beyond those doors.
- **`javascript` names no `webapi`.** The runtime defines the host traits;
  `webapi` implements them. Dependencies point from `webapi` to
  `javascript`, never back.
- **Value roots stay roots.** DOM, Layout, Interaction and the facade may
  depend on value roots (`fileapi`, observers) without depending on the
  facade.
- `tools/crate_ladder` enforces the engine edges.
