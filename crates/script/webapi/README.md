# `webapi`: WebApiEngine

`webapi` is the WebAPI side engine (AGENTS.md 1.4 `javascript` / `webapi`).
Each Page window owns one `WebApiEngine`
(`crates/script/webapi/webapi/src/web_api_engine.rs`). It is the facade: the one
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

## Choosing Web features

The application selects a `browser::WebFeatures` for each profile. Its default
preset is `browser_app::web_modules::full`. An embedding that needs only
IndexedDB and dedicated workers on top of the core can use this preset
instead:

```rust
use browser_app::{web_modules::{dedicated_worker, IndexedDB}, Options, WebFeatures};

let options = Options::with_features(None, |profile| {
    WebFeatures::new()
        .with(IndexedDB::new(profile))
        .with(dedicated_worker())
});
```

The same preset can be shared across profiles or customized for each host.
`WebApiModules` registers the requested subset of the interfaces present in
the binary. An empty selection leaves the core intact. For example, two
profiles in a full build can use different Window bindings.

```rust
use browser_app::{web_modules::WebApiModules, WebFeatures};

let drawing = WebFeatures::new().with(WebApiModules {
    canvas_2d: true,
    dom_geometry: true,
    ..Default::default()
});
let queries = WebFeatures::new().with(WebApiModules {
    xpath: true,
    ..Default::default()
});
```

For direct Cargo builds, `RECHROM_WEB_MODULES` accepts a comma-separated
allowlist. Its names are `svg`, `svg-dom`, `performance-timeline`,
`stream-pipes`, `dom-geometry`, `image-data`, `image-bitmap`, `canvas-2d`,
`offscreen-canvas`, `canvas-encoding`, `html-media`, `xpath`,
`url-pattern`, `web-animations` and `font-loading`. An empty string omits
all modules. Include `svg` when selecting `svg-dom`. A supplied list takes
precedence over the individual Cargo overrides below. With no list or
overrides, all modules are available. The Web build script produces the
list from its command-line options.

`Options::with_features` selects QuickJS by default. The profile's
`ScriptRuntimeProvider` supplies the document and dedicated worker
runtimes independently of feature registration. Without a runtime,
parsing, layout and native form validation remain available. The
`webapi::native` Rust bindings work in both cases. A host can bind a
compiled function to an inert script element through
[`PageHostInput::RegisterNativeScript`](../../browser/README.md).
The current Document owns pending registrations and tracks which
elements have started. A scripted Window
shares its EventTarget table with Rust listeners. A scriptless Document
creates the same kind of table on demand without callback tracing or a VM.

Creating a scripted Window installs the task and environment operations on
`WebApiEngine`. Its DOM bindings install listener invocation and context
teardown. Shared Page code can drive the lifecycle and release an empty
Window slot without linking those implementations into a preview-only
binary. A reused Window keeps its operations and each Document binding
still tears down its own native store.

The first argument of `Options::with_features` selects Intl. A browser host sets
`BrowserContext.features`. A standalone Page using this context and a
document wake can use the same features. Low-level callers can provide
`PageHostEnvironment.web_api` and `PageThreads.workers` directly.

- `WebFeatures::new()` keeps the core DOM, events, HTML, CSS, Window, fetch,
  MessageChannel, BroadcastChannel, DOMRect and HTMLCanvasElement.
  The full preset adds DOMGeometry, Canvas2D, ImageData, ImageBitmap,
  OffscreenCanvas, CanvasEncoding, HTMLMedia, PerformanceTimeline, StreamPipes,
  XPath, URLPattern, WebAnimations,
  FontLoading, IndexedDB, WebGPU, WebGL, Web Audio and DedicatedWorker. Registering WebGL preserves context availability checks.
- `WebFeature::install` is a browser assembly step. The browser hands each
  engine only its own registrations. A `WebApiFeature` works directly with
  `.with(...)`. A feature spanning several engines can implement `WebFeature`
  and call `features.web_api.register(...)` alongside its other registrations.
- `web_modules::PerformanceTimeline` installs Window performance entries,
  User Timing, resource timing buffers, event counts and observer delivery.
  Set `RECHROM_WEB_PERFORMANCE_TIMELINE=0` to exclude this module at build
  time. High Resolution Time, legacy navigation objects and internal event
  timing remain independent.
- `web_modules::StreamPipes` installs WritableStream, TransformStream, their
  text and compression transforms and the ReadableStream pipe methods.
  Dedicated workers inherit the Window selection. Build with
  `RECHROM_WEB_STREAM_PIPES=0` to omit the native pipe algorithms and codecs.
  Fetch and Blob retain readable streams and both reader types in the core.
- `web_modules::DOMGeometry` installs DOMPoint, DOMMatrix, their read-only
  interfaces and DOMQuad. Set `RECHROM_WEB_DOM_GEOMETRY=0` to omit these
  bindings and their clone hooks. DOMRect and client rectangles stay in core.
- `web_modules::SVGDOM` installs SVG element prototypes, animated properties
  and path geometry methods. Without it SVG nodes use `Element` and keep
  their namespaces. `RECHROM_WEB_SVG_DOM=0` excludes just these bindings.
  `RECHROM_SVG=0` also excludes SVG layout, painting, style support and
  document images. Parsing and serialization remain independent.
- The core HTMLCanvasElement reflects dimensions and asks registered
  factories for contexts. Canvas owners are allocated on first use.
  `ImageData` adds pixel buffers and `ImageBitmap` adds bitmap creation,
  transfer and the bitmaprenderer context. `Canvas2D` installs ImageData,
  CanvasRenderingContext2D, CanvasGradient, CanvasPattern, TextMetrics and
  Path2D. `OffscreenCanvas` installs ImageBitmap and canvas transfer.
  The offscreen 2D context needs both drawing and offscreen registration.
  `CanvasEncoding` installs HTMLCanvasElement.toDataURL and toBlob,
  OffscreenCanvas and its convertToBlob method. The profile supplies
  the encoder through `ImageProvider`.
  Dedicated workers inherit the same registrations and clone tags.
  Native build overrides are `RECHROM_WEB_IMAGE_DATA`, `RECHROM_WEB_IMAGE_BITMAP`,
  `RECHROM_WEB_CANVAS_2D`, `RECHROM_WEB_OFFSCREEN_CANVAS` and
  `RECHROM_WEB_CANVAS_ENCODING`. Setting one to zero also omits its dependents.
- `web_modules::HTMLMedia` installs HTMLMediaElement playback, TextTrackList,
  MediaError, TimeRanges, video playback quality and video frame callbacks.
  Each track element exposes a TextTrack with live metadata and mode.
  The media element lists its child tracks in tree order and keeps cue list
  identity across mode changes. WebVTT loading, cue mutation and subtitle
  rendering remain unimplemented.
  The Window owns the player task source and rebinds it on Document reuse.
  Set `RECHROM_WEB_HTML_MEDIA=0` to omit the module at build time.
  Core HTML retains audio and video element creation, reflected attributes
  and poster loading. The decoder provider and Web Audio remain independent.
- `web_modules::XPath` installs XPathEvaluator, XPathExpression, XPathResult
  and the Document methods createExpression, createNSResolver and evaluate.
  Set `RECHROM_WEB_XPATH=0` to exclude them at build time.
- `web_modules::URLPattern` installs URLPattern on Window and any dedicated
  workers it creates. Set `RECHROM_WEB_URL_PATTERN=0` to omit the API while
  retaining URL, URLSearchParams and fetch.
- `web_modules::WebAnimations` registers the Animation, effect, timeline and
  playback event interfaces together with Element.animate, Document.timeline
  and both getAnimations methods. Set `RECHROM_WEB_ANIMATIONS=0` to exclude
  the API at build time. The CSS animations module, scroll animations and
  requestAnimationFrame stay independent.
- `web_modules::FontLoading` registers the FontFace and FontFaceSet interfaces
  and the Document.fonts getter together. Stylesheet font rules use the CSS
  registry independently. Set `RECHROM_WEB_FONT_LOADING=0` at build time to
  remove support for registering the API in any profile.
- Select guest WebAssembly separately via `Options.wasm` or
  `BrowserContext.wasm`. `Options::default()` uses the built-in interpreter.
  `Options::with_features` starts with `wasm: None`, leaving the namespace
  absent. Set `Some(browser_app::Wasm::default())` to enable it or
  `Some(browser_app::Wasm::new(Arc::new(my_provider)))` for another backend.
  The Page and worker agents share the provider. QuickJS automatically
  installs the lazy namespace in each realm and connects JS imports to the
  realm's own engine on first use. An embedding that supplies a custom
  JS runtime controls its own built-ins.
- Select Web Crypto via `Options.crypto` or `BrowserContext.crypto`.
  `Options::default()` and standalone `CreatePageHostEnvironment` use
  `DefaultCryptoProvider`. Explicit `Options::with_features` and
  `BrowserContext::default()` start with `None`. A low-level Page can set
  `PageHostEnvironment.web_api.crypto` directly. One `Arc<dyn CryptoProvider>`
  serves the profile's Windows and workers. `fill_random` fills the entire
  buffer synchronously. `execute` takes an owned `CryptoOperation` and
  completes once on any thread. Bindings settle promises on the owning
  context's task runner. Without a provider, the Web API retains system
  randomness for `getRandomValues` and `randomUUID` and omits SubtleCrypto
  and CryptoKey. Provider failures propagate to the caller. Browser-internal
  randomness and integrity checks are independent of this selection.
- Pass an `Arc<dyn ImageProvider>` through `Options.images` or
  `BrowserContext.images` for bitmap decoding and Canvas export. The
  profile shares this factory across Windows and dedicated workers.
  `create_decoder()` and `create_encoder()` are independently optional.
  Each codec stays on its owning thread. Without a decoder, a Blob cannot
  supply an ImageBitmap. ImageData and Canvas sources already contain pixels.
- Select an optional `Arc<dyn MediaProvider>` in `Options.media` or
  `BrowserContext.media`. The standard app and standalone Page select
  `DefaultMediaProvider`. Explicit assembly starts with no playback.
  `PageHostEnvironment::set_media_provider` binds the selected decoders
  to the platform once. Windows with HTMLMedia share that factory and create
  their own players on demand. Without a provider, `canPlayType` returns the empty
  string, resource selection reports the unsupported source and the
  document skips first-frame fetching. Poster images load independently.
  Web Audio graph registration remains a separate feature. File decoding
  uses the same audio provider as HTML playback. The provider's
  `supports_codec` answers capability queries without opening a stream.
- `DedicatedWorker(factory)` registers the Window binding and a per-Page
  thread factory. The app's `dedicated_worker()` supplies a factory using
  the host's network options, fonts, Intl environment and document wake.
  The Window supplement owns its live workers, forwards BeginFrames and
  terminates workers on context destruction. Cross-thread task sources
  belong to the Window independently of the worker feature.
- `webidl_codegen::GenerateBindingsWithModules` emits a separate IDL table
  and bootstrap string for each optional group in an area. The Worker
  group shares Fetch's IDL types without placing its constructor in the
  base registry. Register Window-owned constructors with `window_constructor`
  so their results keep the Window namespace after Document replacement.
- Implement `WebApiFeature::install` in the existing facade's `modules/`
  directory for cross-area wiring. Register generated IDL and bootstrap
  together. Use `readonly` for partial-interface getters, `window` for
  per-Window supplements, `canvas` for context factories or `native` for
  a lazy private host operation. The registry has no list of modules.
- A configuration shares immutable registration data, its cached DOM
  bootstrap and any explicitly supplied services (such as a profile's
  IndexedDB backend). Realm wrappers and callback queues remain local.
  Initial-document replacement retains the Window's supplements and
  namespace. Each new Document receives a fresh canvas table.
- The application must omit references to unwanted installers for linker
  garbage collection. A runtime selection between two compiled presets
  controls exposure but keeps both in the binary. Cargo can still compile
  the area crates, and code shared with core features remains linked.

Run `cargo test --locked --profile iteration -p webapi --test web_api_features`
to exercise multiple configurations and Window reuse on QuickJS.

## Layout

Phase R (structural, no behaviour change) moved the bindings into this
layout; every package below exists.

```text
crates/script/webapi/
  webapi/                 facade: WebApiEngine, WebApiMutation/WebApiEffect,
                          host-call dispatch glue, cross-area wiring
  webapi_bindings/        JS <-> IDL runtime: bootstrap IDL sources, value
                          conversion, HostResult builders, native references
  webapi_dom/             core/dom: Node, Element, Document, collections,
                          serialization, Range, mutation observers
  webapi_events/          core/dom/events + core/events: Event, EventTarget,
                          listener records and invocation
  webapi_html/            core/html: images, forms, constraint validation,
                          dialog / popover, CloseWatcher, FormData
  webapi_css/             core/css: computed style, CSSStyleDeclaration, style
                          sheets, CSS.supports, SelectorQuery, FontFaceSet
  webapi_window/          core/frame: Window, Location, Navigator, viewport,
                          timers, rAF, task queue, performance
  webapi_fetch/           core/fetch, core/xmlhttprequest, AbortSignal,
                          Navigation API / History, Trusted Types
  webapi_canvas/          core/html/canvas + modules/canvas over `canvas`
  webapi_webgl/           modules/webgl over `webgl` (crates/graphics/gpu)
  webapi_webgpu/          modules/webgpu over `webgpu` (NotSupported GPU)
  webapi_animation/       core/animation: Animation, KeyframeEffect,
                          DocumentTimeline over `animation` (group 9c)
  value roots:            fileapi, intersection_observer, resize_observer

crates/graphics/canvas/            canvas side engine (no script; its README)
crates/graphics/gpu/               webgl, gpu_webgl, webgpu side engines (no script)
```

Dependencies (arrows point at what a crate names):

```text
Page (browser) -> webapi -> webapi_<area> -> webapi_bindings -> javascript
                            webapi_<area> -> javascript (HostValue / HostResult)
                            webapi_<area> -> dom, cssom, style, interaction,
                                             loader transports, canvas, webgl
webapi_<area>/doors.rs: callback types Page implements, carried to the area
                        by the facade (DOMBindingsHost, transports)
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
  identity) stay in the facade, which shares them across areas.
- `webidl_codegen` (wave B0): the WebIDL generator (Blink
  bindings/scripts/bind_gen), a build-dependency of area crates with an
  `idl/` directory of Chromium's pinned `.idl` files. Their build.rs calls
  `webidl_codegen::GenerateForCrate`, which parses the files with `weedle2`,
  merges partials and mixins, fails on any unknown extended attribute and
  writes `$OUT_DIR/webidl.rs` (included by the area's `idl` module): per
  interface a `<Name>Impl` trait, `Dispatch<Name>(imp, operation, member,
  arguments) -> Option<HostResult>` and a `<Name>_INTERFACE` registration
  entry; per dictionary a struct with reader and writer; per enum a Rust
  enum. The runtime half is `webapi_bindings::idl` (IDL value conversion,
  `IDLException`, `IDLRegistry`, the wire helpers).
  For named facade calls, `IDLInterfaceEntry::DispatchIndex` searches a
  sorted slice of native member indices. The generated getter, setter and
  operation arms use the same declaration indices as `__idlMember`.
  For DOM, HTML and canvas nodes, `IDLRegistry::Declaring` pairs each
  candidate interface with its own local member index. Both the cached
  getter plan and dynamic lookup pass the selected declaration to
  `Dispatch<Name>At`. This skips a second name lookup even when inheritance
  changes the declaring interface. Named callers use the same dispatch arms.
  An unknown name returns `None` so the caller can try the parent interface.
  Constructors, iterator steps and stringifiers keep their protocol keys.
  Each module emits its own ordered attribute tables and ordinary method
  signatures. The shared `idlAttributes` and `idlMethod` installers create
  the callbacks once per realm. Custom descriptors, overloads, promises
  and multi-slot arguments retain their generated wrappers. The Rust
  runtime shares accessor bodies by IDL value type and keeps the declaring
  member's exception context at each conversion site.
  Wave B1: an area that installs its interfaces through generated
  bindings calls `webidl_codegen::GenerateBindings(&[Binding { interface,
  native, host }])` instead: only the named members are bound (`native`:
  `<Name>Impl` method + dispatch arm; `host`: installed, still answered by
  the facade's dispatch), and the generator also writes `$OUT_DIR/webidl.js`
  (`emit_js`), exposed as the area's `BOOTSTRAP_SOURCE`: per interface the
  interface object (a class extending its parent, `Illegal constructor` or
  the bound constructor through `__idlConstruct`), constants, attributes
  (native getters from `__domCreateGetter`, `__domAttributeSet` setters,
  [LegacyLenientThis], [PutForwards], [Replaceable], [LegacyUnforgeable]
  as non-configurable prototype members since host wrappers have no
  creation hook), operations with `name` / `length`, receiver brand checks,
  argument-count TypeErrors, the ECMAScript conversions that may call
  author code (ToString, ToNumber with the full 8/16/32-bit integer
  conversion, interface brands, callback functions, callback interfaces,
  dictionaries read in member order, unions), Web IDL overload resolution
  (count, then the distinguishing argument's type; the selected index
  crosses first) and DOMException rethrow for [RaisesException]. A
  callback interface (EventListener) converts as Blink's V8 callback
  interfaces do (`idlCallbackInterface`): a function is held itself, any
  other object as one function per object and operation that looks the
  operation (`handleEvent`) up each time it is called and calls it with the
  object as `this`, so removal finds the registration. The generated reader
  takes dictionary arguments directly from ordered slots, one host value per
  member. It also reads named records for nested values. Unions with a
  dictionary cross as `[is_dictionary, value, members...]`
  (`WireUnionDictionary`). Sequence return values cross as host Arrays (a
  new JavaScript Array per call); a last sequence argument is iterated and
  converted by the wrapper (`idlSequence`) and its elements cross as the
  remaining values, like a variadic argument's. Wave B2: a last argument
  that is a record, a sequence of sequences or records, or a union with a
  sequence or record member (Headers' HeadersInit) takes the structured
  wire: the wrapper runs the Web IDL sequence (3.2.27), record (3.2.28:
  enumerable own properties) and union (3.2.24 steps 12-13: @@iterator
  selects the sequence) conversions and appends a tagged result (`0,
  value` / `1, count, items...` / `2, count, key, value...`;
  `idlSequenceFlat`, `idlRecordFlat`, `idlUnionFlat`), which
  `R::WireStructured` rebuilds as the Array / Record values the sequence
  and record conversions read (a union reaches the implementation as that
  HostValue). `iterable<V>` / `iterable<K, V>` (binding member
  `"iterable"`) generate `<Name>Impl::iterationItem(index)` and the
  `__idlIterate` dispatch arm; the bootstrap's `idlIterable` installs
  entries / keys / values / forEach / @@iterator and a "<Name> Iterator"
  prototype (over %IteratorPrototype%) whose next() asks for the item at
  its index of the current list, and a value iterable over an indexed
  getter uses %Array.prototype%'s methods (`idlArrayIterable`). A
  [Global] interface (Window) gets its interface object and prototype as
  usual, the realm global's [[Prototype]] becomes its prototype, and its
  bound regular attributes and operations are installed on the global
  object itself (an undefined / null receiver selects the global,
  `idlGlobalReceiver`; [Replaceable] redefines the global's own property;
  [LegacyUnforgeable] members are non-configurable own properties of the
  global). `Function` is the Web IDL built-in callback. Wave B2: an
  EventHandler attribute (`attribute EventHandler onfoo`, also
  OnErrorEventHandler / OnBeforeUnloadEventHandler) of a bound interface
  is installed without being named in the binding (a [RuntimeEnabled]
  one only when named) and gets no `<Name>Impl` method: the bootstrap's
  `idlEventHandler` getter / setter call the facade's
  `__eventTargetHandlerGet` / `__eventTargetHandlerSet` with the name
  minus `on` (EventTarget::Get/SetAttributeEventListener, Blink's event
  handler attributes); [LegacyLenientThis] and the [Global] receiver
  apply, and a Window handler runs in the Window's own bindings. Wave B3: an
  optional sequence argument takes the structured wire (missing vs
  empty); the operation's one dynamic-width argument (sequence,
  structured value, or a dictionary with a structured member) crosses at
  the end of the wire whatever its position (`Emitter::WireOrder`; Blob's
  blobParts before its options, File's fileBits), the wrapper still
  converting in argument order; a dictionary argument's structured member
  (RequestInit / ResponseInit `headers`) crosses after the dictionary's
  slots, its slot carrying `true` (`DictionaryInput::StructuredMember`). A union
  converts a buffer-source member (`idlBufferSource`, after its interface
  members) as an argument of a buffer type does; a static and a regular
  operation sharing an identifier (Response.json / Body.json()) are
  separate members, the static one dispatching as `static <name>`. A static operation crosses as `__idlStatic` with its
  interface and name. `IDLException` keeps `NotImplemented` inline and boxes
  the payload only when an exception is raised. Inspect it with `Data()`
  or `AsDOM()`. `IntoThrown()` moves the original script value into a
  rejection without changing its identity. Buffer sources (ArrayBuffer, ArrayBufferView, BufferSource,
  typed arrays) are brand-checked by their internal slots
  (`idlIsBufferSource`, also the overload test) and cross as a copied
  ArrayBuffer (`idlBufferSource` -> `HostValue::Bytes` ->
  `R::IDLBufferSource`); a [PassAsSpan] union of a typed array and a
  sequence of its element type (WebGL's Float32List) crosses as that typed
  array's bytes from either branch (`idlSpan`) and reaches the
  implementation as `Vec<T>` (`R::ConvertSpan` over
  `webapi_bindings::typed_array`), as Blink passes one span for both. A
  [PermissiveDictionaryConversion] dictionary converts a non-object as the
  empty dictionary. An interface-typed value lent with its native owner
  (`HostValue::Retained`: a wrapper of another host namespace) converts to
  its wrapper; an implementation that needs the owner (AbortSignal, Event)
  reads the raw value. `webapi_bindings::bootstrap::
  ComposeDOMBootstrap` splices each area's source into `dom_webidl.js` at
  that area's `/*@webidl-generated:<area>@*/` marker (events, dom, css
  after EventTarget; html after HTMLElement; `webapi::DOMBootstrapSource`).
  [HTMLConstructor] constructors are generated as constructHTMLElement
  calls with the interface's local name. `GenerateForCrate` (every member
  native, no JavaScript) remains for the generator's own tests; every area
  with an `idl/` directory now uses `GenerateBindings`. The facade's
  registry (`dom_bindings::GeneratedBindings`) records
  each registered interface's area; a node member goes to the most derived
  declaring interface the node implements (html interfaces derive from the
  dom ones through the unregistered HTMLElement) and that area's
  `Implements` / `Dispatch`, ahead of the hand-written intercepts.
  Moved in B1 (`webapi_dom` idl/: node, element, document,
  document_fragment, character_data, text, comment, cdata_section,
  processing_instruction, the ParentNode / ChildNode /
  NonDocumentTypeChildNode / NonElementParentNode mixins, range,
  node_range, abstract_range and the GetRootNodeOptions /
  ImportNodeOptions / ElementCreationOptions dictionaries): Node, Element,
  CharacterData, Text, Comment, CDATASection, ProcessingInstruction,
  DocumentFragment, Document, Range / NodeRange / AbstractRange are
  generated interface objects; their natives are `node_binding` and
  `range_binding` (`bindings::Dispatch`, `Construct`, `DispatchRange`).
  New in B1: Node.replaceChild (DOM `kReplaceChild`), Element.outerHTML's
  setter (`kSetOuterHTML` through the Page fragment parser), the
  CharacterData partial mutators (`kReplaceCharacterData`),
  Element.toggleAttribute / getAttributeNS / hasAttributeNS /
  removeAttributeNS, Node.compareDocumentPosition / getRootNode /
  isConnected / isSameNode natively, `new Text()` / `new Comment()` /
  `new DocumentFragment()`, Range.cloneContents
  (`Document::CloneRangeContents`), Range's stringifier
  (`Document::RangeText`), compareBoundaryPoints, isPointInRange,
  comparePoint, intersectsNode and the setStart/EndBefore/After family.
  Wave B2 (dom): ParentNode prepend / append / replaceChildren (Element,
  Document, DocumentFragment), ChildNode before / after / replaceWith
  (Element, CharacterData) and Node.normalize are native: the binding
  converts the (Node or DOMString) arguments and records one
  `kInsertNodes` / `kNormalize` DOM mutation, and the DOM engine
  (`dom::tree_mutation::InsertNodes`, `Normalize`) runs node.cc's
  ConvertNodeUnionsIntoNode, the viable-sibling lookup, the insertion and
  Text::MergeNextSiblingNodesIfPossible with the removal focus steps.
  Inserted nodes (a DocumentFragment argument's children) each get a
  connected-subtree discovery. Behaviour changes (Blink-correct): several
  arguments are inserted as one DocumentFragment (strings become Text
  nodes of the receiver's document), ChildNode methods use the viable
  sibling, replaceWith replaces in place, HierarchyRequestError is thrown
  before anything moves, normalize walks the subtree in post order.
  Fragment insertion still records one childList MutationRecord per
  inserted child (the DOM engine's existing fragment insertion).
  Document's images / embeds / plugins (ImplementedAs=embeds) / links /
  forms / scripts / anchors, getElementsByName, write / writeln and
  Range.cloneRange are host members of the generated interfaces: the
  facade answers the collections with live `webapi_dom::collections`
  kinds (html_collection.cc's kDoc* matching, name_node_list.cc's
  NameNodeList, a NodeList), write / writeln concatenate their DOMString...
  arguments into the existing parser-insertion arm, and cloneRange creates
  a new native Range over the same boundary points. document.idl's
  TrustedHTML write / writeln overloads are commented out (a TrustedHTML
  converts through its stringifier). Behaviour changes (Blink-correct):
  the collections are [SameObject], links / anchors exist,
  getElementsByName is live, plugins is embeds.
  Element's CSSOM View attributes (scrollTop / scrollLeft with their
  setters, scrollWidth / scrollHeight, clientTop / clientLeft /
  clientWidth / clientHeight) are host members of the generated Element;
  the facade's `ElementScrollAttribute` answers them through the Layout
  doors (`scrollOffset`, `metric`) as before. Document's queryCommand*
  operations are host members prepared by the facade's
  `PrepareEditorCommand` (the generated wrapper does the arity and
  DOMString conversion, [RaisesException] rethrows its DOMException);
  `execCommand` preserves its DOMString or TrustedHTML value until the
  editor requests it. The DOM area retains the Window store only after
  matching a command. Its `DocumentEditorCommandHost` resolves the original
  Document after name conversion. The Window invokes Trusted Types in the
  calling ScriptState and propagates the original exception if conversion
  fails.
  Wave B2 (geometry): `idl/` adds Chromium core/geometry's dom_rect,
  dom_rect_read_only, dom_rect_list and dom_rect_init `.idl` files
  (`inherit attribute` lowers to the derived interface's own accessor
  pair; an interface with an indexed getter and no iterable gets
  @@iterator = %Array.prototype.values%). DOMRectReadOnly, DOMRect and
  DOMRectList are native (`geometry`: `DOMRectNative`,
  `DOMRectListNative`, NanSafeMin/Max top/right/bottom/left, toJSON) and
  their objects are wrappers of the Window's store
  (`dom_bindings/geometry_wrappers.rs`, lent as `GeometryWrappers`; a
  DOMRectList's indexed properties are intercepted, its rects keep one
  wrapper each). Element.getClientRects / getBoundingClientRect are host
  members of the generated Element answered over the Page's geometry door
  (a new DOMRectList / DOMRect per call). `ElementGeometry` requests
  either the client rectangles or the bounding rectangle. The Page
  borrows the current Layout node once. Layout scales individual
  bounds for the list and scales their union for the bounding rectangle
  (Blink `core/dom/element.cc:3373-3384,3424-3467`). The bootstrap DOMRect classes
  and the `clientRects` host member are gone. Behaviour changes
  (Blink-correct): DOMRectReadOnly is read-only, DOMRect.fromRect /
  toJSON are the generated members, NaN-safe edges, a rect with zero
  width or height is empty for the union, `item()` and indices return
  the same DOMRect object.
  Geometry, matrices and points: `idl/` adds Chromium core/geometry's
  dom_matrix_read_only, dom_matrix, dom_matrix_init, dom_matrix_2d_init,
  dom_point_read_only, dom_point and dom_point_init `.idl` files.
  DOMMatrixReadOnly / DOMMatrix (`dom_matrix`: a `gfx::Transform` and the
  is2D flag, as Blink's `matrix_` / `is2d_`) and DOMPointReadOnly /
  DOMPoint (`dom_point`) are further `geometry::GeometryObject` wrappers of
  the Window's store; the readonly operations copy into a new DOMMatrix
  and run the *Self operation on it, the *Self operations return the same
  wrapper. The DOMString constructor and setMatrixValue parse the
  <transform-list> in `dom_matrix::transform_list` (literal arguments
  only; math functions are a SyntaxError until Style exposes a single
  value parse of `transform`). The generator installs [LegacyWindowAlias]
  globals (WebKitCSSMatrix) and rethrows a [RaisesException] stringifier's
  DOMException.
  Wave B2 (DOMTokenList): `idl/dom_token_list.idl` is bound natively
  (`dom_token_list`: the token set is the live attribute's
  SpaceSplitString, each update step one setAttribute mutation the facade
  emits; replace is infra's set replace; supports throws, as for a list
  without supported tokens). Element.classList is a host member of the
  generated Element: the facade keeps each element's one list per
  attribute (`dom_bindings/token_lists.rs`, [SameObject]) as a wrapper of
  the Window's store whose indexed properties are intercepted;
  [PutForwards=value] is the generated setter. HTMLIFrameElement.sandbox
  (its .idl is not bound) is a bootstrap accessor over the same native
  list (`__domTokenListSandbox`). The bootstrap DOMTokenList class is
  gone. Behaviour changes (Blink-correct): remove() on an absent
  attribute does not create it, toggle(token, false) on an absent token
  does not set the attribute, replace() follows set replace, errors are
  the DOMException names Blink throws, iteration is the indexed
  %Array.prototype% iterator.
  (The hand-written members over them at the time, Element.attributes and
  Range.createContextualFragment among them, were all routed by group 9.)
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
  `webapi::realm_global::{WindowPerformanceTiming, LocationNavigation}`
  and `webapi::dom_bindings::{ViewportScrollState, ViewportScrollBehavior}`
  re-export the area's types.
  Wave B1 (routed): `idl/` holds Chromium's location, navigator (+ the
  NavigatorID / Language / OnLine / Cookies / ConcurrentHardware mixins,
  core/events navigator_events and modules/plugins navigator_plugins),
  plugin_array, mime_type_array and screen `.idl` files (each header
  names what is not bound: Location.ancestorOrigins,
  Navigator.hardwareConcurrency and the uncopied DeviceMemory /
  AutomationInformation / UA mixins, Screen.onchange / isExtended).
  `bindings::Dispatch` maps the Window-owned LOCATION, NAVIGATOR, SCREEN,
  PLUGINS and MIME_TYPES objects to `LocationBinding` (Location::
  SetLocation, reload and the component setters of location.cc; the
  navigation request is returned as `WindowOperation::navigation`),
  `NavigatorBinding`, `ScreenBinding` and `EmptyPluginArray`. The
  generated interface objects are installed at the DOM bootstrap's
  `window` marker; the objects are ordinary platform objects
  (`UsesOrdinaryProperties`) whose prototypes `window_webidl.js` sets.
  `window_calls::DispatchWindowObject` (called by the facade's Window
  bindings with the Window state) recognises a generated getter, setter, operation or `__domHasInterface`
  brand check whose receiver is one of them; `PrepareInvocation` runs it
  and hands the navigation to the `LocationNavigator` door after the
  Window borrow is released.
  Wave B2 ([Global]): `idl/` adds Chromium's window, window_properties,
  window_or_worker_global_scope (+ the core/scheduler timers partial),
  universal_global_scope, frame_request_callback, void_function and
  dom_high_res_time_stamp `.idl` files (window.idl's indexed getter and
  WindowProperties' named getter are commented out). `Window` and the
  [LegacyNoInterfaceObject] `WindowProperties` are generated interface
  objects (the global's chain is Window.prototype -> WindowProperties ->
  EventTarget.prototype); innerWidth / innerHeight / outerWidth /
  outerHeight / devicePixelRatio, scrollX / scrollY / pageXOffset /
  pageYOffset ([Replaceable]), setTimeout / setInterval (both overloads) /
  clearTimeout / clearInterval, queueMicrotask, requestAnimationFrame /
  cancelAnimationFrame are installed on the global by the generated
  bootstrap and implemented by `bindings::WindowGlobalBinding` over the
  viewport, DOMTimer and ScriptedAnimationController
  (`bindings::DispatchWindow`). `window_calls::WindowGlobalCall`
  recognises their generated
  getter (`__domAttributeGetter` with interface `Window`) and operation
  calls (`__domInvoke` with the global as receiver); the facade runs them
  in invoke(); the scroll offsets read the DOM bindings' viewport scroll door.
  These names left the realm global host's `GlobalNames`. Still on the
  realm global host or the Window bootstrap: window / self / document /
  location / navigator / screen / performance / history / navigation,
  reportError / structuredClone and getComputedStyle (scroll / scrollTo /
  scrollBy and getSelection are routed in group 4). MediaQueryList (routed):
  `idl/media_query_list.idl` (`media_query_list`): MediaQueryList is a
  native EventTarget of the Window's wrapper store (the facade's
  `WindowWrapperStore` implements `webapi_window::window_members::WindowAreaStore`, for which `MediaQueryListStore` is implemented), media / matches are
  native, addListener / removeListener are host members the facade
  answers through EventTarget's initial add / removeEventListener
  (captured by the DOM bootstrap), and matchMedia is a host member of the
  generated Window answered by the store's `MediaQueryMatcher`
  (`webapi_window::window_members`). WebApiEngine hands
  the Window's media values to the store after every viewport /
  preference mutation (`MediaFeaturesChanged`); the lists whose result
  changed and that have `change` listeners are queued once each and
  dispatched as trusted `change` events (a plain Event: no native
  MediaQueryListEvent yet) before the next frame's requestAnimationFrame
  callbacks, and a queued change keeps the frame pending. onchange is a
  generated EventHandler attribute; the bootstrap MediaQueryList class, matchMedia and the realm
  global's `__mediaQueryMatches` are gone. History and Performance are
  routed below (History) and in wave B2 group 3 (Performance).
  History (routed): `idl/history.idl` is bound in full;
  `history::HistoryBinding` implements `HistoryImpl` over interaction's
  History (whose `HistoryEnvironment`, re-exported from `doors`, the Page
  implements) in the facade's script invocation, converting script values
  through `history::HistoryScriptValues`; `bindings::DispatchHistory` takes
  the History the facade resolved from its wrapper. The facade's
  `PrepareHistoryMember` (`webapi_window::window_members`) recognises the
  generated getter, setter and operations on the Window's History wrapper
  and runs them as `window_members::WindowMembers::DispatchHistoryGenerated` in the
  Window's navigation script invocation, tracing the History afterwards;
  brand checks read the wrapper's native owner. `window.history` stays the
  bootstrap getter over `__navigationHistoryWindow`; the bootstrap History
  class and the other `__navigationHistory*` members are gone.
  The Window's History is held by `history::HistoryOwner` in the Window
  wrapper store (`window_members::WindowAreaState::history`), which roots its wrapper and
  releases the root on ExecutionContext teardown.
- `webapi_events` (wave R2): the Web IDL side of Blink core/dom/events and
  core/events over the translated Events and EventTargets of
  `interaction::events`. It holds the Event wrapper table and its trace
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
  host graph's listener edges and AbortSignal algorithms), plus
  `realm_events::RealmEventHost` (below). Since the facade-routing pass,
  `realm_events` holds the realm's Event wrapper state (`RealmEvents`:
  wrapper table, script-dispatched Event in flight, event-state helper,
  wrapper ids), FireEventListeners' script invocation
  (`DispatchEventListeners`: binds the dispatched Event, runs each
  listener the translated EventTarget selects through
  `FireEventListenersWithInvoker` with every host borrow released),
  dispatchEventForBindings (`PrepareGeneratedDispatch`,
  `PrepareSyntheticDispatch`), a bound Event's dispatch-view reads
  (`GetBoundEvent`) and its preventDefault / stop* (`CallBoundEvent`).
  The facade keeps the public entry points (`DispatchEventListeners*`,
  which enter the realm's namespace), the event-handler attribute glue
  and the listener-target table. Event handler content attributes
  (`onclick="..."`, `<body onload>`): the DOM records each `on*`
  attribute change (`dom::attribute_lifecycle::
  EventHandlerAttributeChange`, also for cloned elements); the facade's
  `dom_bindings::event_handler_attributes` applies the recorded changes
  (HTMLElement / SVGElement::ParseAttribute's event name table and
  HTMLBodyElement's Window forwarding, `webapi_events::
  event_handler_attributes`) before the listener table is read (listener
  queries, dispatch, EventTarget bindings); each listener's callback is a
  `ContentAttributeHandler` (JSEventHandlerForContentAttribute) compiled on
  first invocation or `onfoo` read by the bootstrap's
  `__compileEventHandler` (the realm-original Function constructor with
  nested `with` scopes document -> form owner -> element, standing in for
  V8's CompileFunction context extensions); `__callEventHandler` processes
  the return value (special error handling, OnBeforeUnloadEventHandler). The
  DataTransfer / InputDeviceCapabilities wrappers and
  DataTransfer.setDragImage are `webapi_events::data_transfer` (phase T).
  Moved in B1 (`idl/`: Chromium's Event, CustomEvent, UIEvent, MouseEvent,
  KeyboardEvent (subset: no constructor or initKeyboardEvent), InputEvent
  and EventTarget `.idl` files with their `*Init` / listener-options
  dictionaries; build.rs `GenerateBindings`): EventTarget, Event,
  CustomEvent, UIEvent, MouseEvent and KeyboardEvent are generated
  interface objects at the `events` marker, ahead of the dom area.
  `script_event_binding` and `event_target_binding` implement their
  traits (constructors read the generated dictionary readers);
  `bindings` exposes `INTERFACES`, `Implements`, `Dispatch` and the two
  ports the facade implements: `EventBindingHost` (the Event wrapper table,
  CustomEvent::detail_ stored with the wrapper in `BoundEvents` with its
  traced edge, the Window's EventTimeStampContext for Event.timeStamp) and
  `EventTargetBindingHost` (listener records: the former
  add/removeEventListener glue, `new EventTarget()` through
  `WindowWrapperStore::CreateGenericEventTarget`). The facade registers the area
  (`IDLArea::Events`) and routes `DispatchEventsMember` (most derived
  declaring events interface the receiver implements) ahead of the
  hand-written members: host reads of a bound Event (then `realm_events::GetBoundEvent`),
  `__domAttributeGetter` / `__domAttributeSet`, operations in `call` and
  constructors in `__idlConstruct`; the generated dispatchEvent (one
  argument) is prepared as `PrepareGeneratedDispatch` into the existing
  `PrepareSyntheticDispatch` (uninitialized Event: InvalidStateError). A
  CustomEvent wrapper's prototype is CustomEvent's (`PrototypeFor`). UIEvent
  `view` accepts this realm's global (`ViewFromValue`). On the Window,
  `new EventTarget()` and brand checks of Window-namespace wrappers run in
  the Window's own bindings (`webapi_window::window_calls::IsWindowSupplementCall`). Still hand-written:
  InputEvent (its StaticRange is a script object, so `targetRanges` and
  getTargetRanges cannot cross as interface values), MouseEvent.fromElement
  / toElement (script getters after the marker), document.createEvent and
  the window_webidl.js Event subclasses (MessageEvent constructs through
  the generated Event constructor with `super()`; NavigateEvent creates
  its own native event; FormDataEvent is generated in the fetch area,
  group 4).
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
  The facade keeps the `__navigation*` dispatch, the
  wrapper store, the EventTarget glue and the Navigation
  ScriptInvocation.
  Wave B1 (routed): `idl/` holds Chromium's abort_controller,
  abort_signal and the trusted_html / trusted_script / trusted_script_url
  / trusted_type_policy / trusted_type_policy_factory /
  trusted_type_policy_options `.idl` files (defaultPolicy is carried as
  nullable, as TrustedTypePolicyFactory::defaultPolicy returns null; the
  runtime-disabled fromLiteral / createParserOptions and the factory's
  introspection are not bound). `abort_signal::AbortBinding` and
  `trusted_types::TrustedTypesBinding` implement the generated traits;
  `bindings::DispatchAbort` / `DispatchTrustedTypes` select them by the
  receiver's native `ScriptInterfaceName`. The facade registers the area
  (`IDLArea::Fetch`), answers its brand checks from the native object and
  prepares every generated member, constructor (`__idlConstruct`) and
  static operation (`__idlStatic`) as a continuation with the script
  invocation (`dom_bindings/fetch_bindings`), since AbortSignal's
  algorithms dispatch events and policies call author callbacks; on the
  Window, AbortController construction and the static operations run in
  the Window's own bindings like the former `__abort*` members. The
  generated interfaces are installed at the DOM bootstrap's `fetch`
  marker. AbortSignal.onabort is a generated EventHandler attribute (the
  `__abort*AttributeListener` members are gone). Still bootstrap script:
  `trustedTypes` and Document.execCommand's TrustedHTML union test (the
  remaining `__trustedTypesFactory` / `__trustedTypesIsHTML`).
  Wave B2: Chromium's headers.idl is bound natively (`headers`:
  FetchHeaderList's validation, combination and sort-and-combine,
  headers.cc's append / delete / get / getSetCookie / has / set and the
  HeadersInit fill, the pair iterable over the sorted and combined list;
  the guard is always "none"). A Headers wrapper lives in the document
  bindings' native store, like the Trusted Types objects, and is
  dispatched by `WindowWrapperStore::DispatchGenerated` without a script
  invocation. Request and Response own a Headers object (wave B3).
  Navigation API (routed): `idl/` holds Chromium's navigation_api files
  (navigation, navigation_history_entry, navigation_destination,
  navigation_transition (`from` spelled nullable), navigation_activation,
  navigation_precommit_controller, navigate_event and its dictionaries;
  event_init is copied for NavigateEventInit; [SupportsTaskAttribution] is
  dropped from the intercept callbacks). `navigation::NavigationBinding`
  implements the generated traits over interaction's owners; the
  NavigateEvent constructor, formData and sourceElement are host members
  (`NavigationState::InvokeHost`). The facade's `PrepareFetchMember`
  prepares every generated getter, operation and `__idlConstruct(
  'NavigateEvent')` (a Window supplement call) on the Window's wrapper
  store, and `WindowWrapperStore::DispatchGenerated` runs
  `bindings::DispatchNavigation` in the Window's navigation script
  invocation. The bootstrap Navigation classes are gone; window_webidl.js
  keeps only the `__navigationEventBase` Event-member overrides of
  NavigateEvent.
  `window.navigation` stays the `__navigationWindow` getter.
  XMLHttpRequest (routed): `idl/` also holds Chromium's xml_http_request,
  xml_http_request_event_target and xml_http_request_upload.
  `xml_http_request::XMLHttpRequestBinding` implements
  `XMLHttpRequestImpl` over a native XMLHttpRequest (xml_http_request.cc's
  state machine); `bindings::DispatchXMLHttpRequest` selects it and
  `Implements` follows inheritance within the area. The requests live in
  the Window's wrapper store (`__idlConstruct('XMLHttpRequest')` is a
  Window supplement call) over an EventTarget from
  `event_listeners::CreateGenericTarget` (`CreateEventTarget`). The facade
  (`webapi_fetch::window_fetch`) implements the doors:
  `XMLHttpRequestLoaderHost` is the Window's `XMLHttpRequestLoader`
  (WindowJavaScriptBindings' `xhr`, shared as `Rc<RefCell<_>>` with the
  store), `XMLHttpRequestEventDispatcher` dispatches trusted events
  through the store's listener invocation (progress events are plain
  Events: there is no native ProgressEvent yet). The Window's networking
  task takes `TakeCompletedNative` completions (and wakes at
  `NextNativeDeadline` for loader timeouts) and hands them to the store
  (`XMLHttpRequestCompletion`), which adds the resource timing entry as
  before and runs DidFinishLoading / DidFail / DidTimeout. A request in
  flight roots its wrapper ([ActiveScriptWrappable] HasPendingActivity,
  root reason 13); ExecutionContext teardown disposes it. `response` is a
  host member (`XMLHttpRequest::ResponseValue`): text, null and the
  ArrayBuffer cross as values, json parses with the realm's intrinsic
  JSON (null when the text does not parse) and the Blob is a native Blob.
  send() extracts its XMLHttpRequestBodyInit with `body::ExtractBody`
  (Blob, buffer source, FormData multipart, URLSearchParams, string; the
  body's Content-Type when none is set). The bootstrap XMLHttpRequest
  class is gone; its EventHandler attributes are generated.
  Wave B3 (routed, `body_bindings::DispatchBody`): `idl/`
  adds Chromium's blob, blob_property_bag, file, file_property_bag
  (core/fileapi), url, url_file_api, url_search_params (core/url),
  form_data (core/html/forms), body, request, request_init, response and
  response_init (core/fetch). Blob, File, URL, URLSearchParams and
  FormData live in this area, not one per Blink directory, because the
  BodyInit / XMLHttpRequestBodyInit unions brand-test them in this model
  and request / XMLHttpRequest body extraction reads their natives (an
  area names no other area). `blob::Blob` wraps the File API root's
  canonical `fileapi::File` (a plain Blob's data is an unnamed File) and
  takes its identity, so one File value has one wrapper; `form_data`
  binds interaction's `FormDataObject` (constructor: host member, the
  facade's form construction door); `dom_url` maps KURL to the `url`
  crate (URL setters are `url::quirks`) and createObjectURL /
  revokeObjectURL to the Document's `PublicURLManager`; `request` /
  `response` own their header list through `headers::Headers` (guard
  "none") and a `body::Body` (bytes or EncodedFormData, complete when
  created), and `body::ExtractBody` is request.cc's ExtractBody.
  Promise results (`Promise<T>` crosses as the returned host value)
  are created and settled in the call with the realm runtime
  (`promise`: PromiseResolve, NewPromiseCapability + reject); an
  exception of a promise member rejects. JSON parse / stringify are the
  facade's `promise::ScriptJSON`. RequestInit / ResponseInit `body` is
  spelled `BodyInit?` (the fetch union without ReadableStream) instead
  of Blink's `any`. Blob.stream and the Request and Response body getters
  share the readable stream implementation described below. Blob.textStream,
  Blob.bytes, File.lastModifiedDate and Body.formData / bytes / textStream
  are unbound.
  Routing (phase B): the facade's `PrepareFetchMember` prepares the
  generated members of Blob, File, FormData, URL and URLSearchParams and
  `WindowWrapperStore::DispatchGenerated` runs `DispatchBody` with a
  `BodyBindingContext` (`webapi_fetch::window_fetch`): the realm's
  intrinsic JSON.parse / JSON.stringify captured by the DOM bootstrap
  (`__jsonParse` / `__jsonStringify`, `RealmJSON`), the DOMException
  factory, getrandom and the Document's base URL. Their wrappers get
  ordinary properties and their generated prototypes (the store's
  `classes`). FormData's constructor is the generated `__idlConstruct(
  'FormData', form, submitter)`: the facade checks the HTMLFormElement /
  HTMLElement brands and constructs through the Page's form construction
  door. Every File value (FormData entries, ElementInternals form values,
  DataTransfer items, FileList) is the fetch area's `Blob::FromFile`
  wrapper, one per canonical File; ElementInternals.setFormValue passes
  native File / FormData wrappers through. XMLHttpRequest's json response
  parses with `RealmJSON` and its blob response is a native Blob. The
  bootstrap Blob / File / FormData / URL / URLSearchParams classes, the
  `NativeFormFile` projection (`__formDataFile*`), webapi_html's FormData
  port and the realm global's `__urlParts` / `__urlDecodeForm` URL records
  are gone. Behaviour changes (Blink-correct): Blob types are normalized
  per Blob::NormalizeType, `endings: 'native'` is honoured, a plain Blob
  appended to FormData becomes a File named "blob", URL setters and
  URLSearchParams follow the URL Standard (`url` crate), `new URL(relative)`
  without a base throws, createObjectURL registers in the Document's
  PublicURLManager.
  Request, Response and fetch() (routed): Request / Response route like
  Blob. fetch is a host member of the generated Window
  (webapi_window's copy of window_or_worker_global_scope_fetch.idl, its
  RequestInfo / RequestInit crossing as `any`): the facade
  (`webapi_fetch::window_fetch`) calls the bootstrap's
  `__fetchRequest`, which invokes the initial value of Request as
  constructor (a throw rejects the promise) and hands the Request to
  `__fetchStart`; `global_fetch::StartFetch` answers a blob: URL from the
  Document's PublicURLManager or prepares the load, which the Window's
  loader runs as a native job (`XMLHttpRequestLoader::StartFetch`,
  `LoaderClient::Fetch`). The networking task resolves the promise with
  `global_fetch::NetworkResponse` (Response::FromNetwork) or rejects with
  "Failed to fetch". An abort algorithm on the request's signal records
  the reason; the aborting invocation cancels the load and rejects with
  it when it returns (FetchManager::Loader::Abort). The bootstrap Body /
  Request / Response / fetch and the realm global's script-callback
  `__request` / `__requestSync` / `__cancelRequest` jobs are gone.
  Behaviour changes (Blink-correct): Request / Response follow request.cc
  / response.cc (method normalization and validation, mode / credentials /
  cache enums, dependent signals, bodies of every BodyInit kind with their
  Content-Type, one-time bodies, Response.json / redirect / error
  validation); fetch() bodies are sent for Blob, FormData (multipart) and
  URLSearchParams, the response carries the transport's header list, and
  blob: URLs read the PublicURLManager registry.
  Streams (routed, `streams`): `idl/` adds Chromium core/streams'
  readable_stream, readable_stream_default_controller,
  readable_stream_default_reader, readable_stream_generic_reader,
  readable_stream_get_reader_options, readable_stream_read_result,
  queuing_strategy_init, count_queuing_strategy and
  byte_length_queuing_strategy `.idl` files. They live in this area, not
  one of their own, because Response.body is a ReadableStream (an area
  names no other area). `streams` translates readable_stream.cc (state
  readable / closed / errored, [[disturbed]], Cancel, Close, Error,
  FulfillReadRequest, LockAndDisturb, the constructor's InitInternal),
  readable_stream_default_controller.cc (QueueWithSizes, close / enqueue /
  error, desiredSize, ShouldCallPull / CallPullIfNeeded with [[pulling]] /
  [[pullAgain]], the start and pull promise reactions, CancelSteps /
  PullSteps), the default and generic reader (read requests, closed
  promise, releaseLock, cancel) and miscellaneous_operations.cc
  (PromiseCall, the underlying-source algorithms with the controller as
  extra argument, StrategyUnpacker, size algorithms). The facade's
  `PrepareFetchMember` prepares the generated members and
  `WindowFetch::DispatchGenerated` runs `streams::DispatchStreams` in the
  Window's ScriptState invocation (author start / pull / cancel / size
  callbacks, promises and their reactions through `ScriptInvocation`,
  which gained ToNumber and RangeError); each member and reaction
  republishes the stream's Trace (stream -> controller, reader; their
  queued chunks, algorithms, stored error and resolvers). Response.body is
  a host member (`window_fetch::ResponseBody`): the body's stream is
  created on first read with the body bytes as one Uint8Array chunk and
  closed (BodyStreamBuffer), kept by the Body, and bodyUsed / the body
  consumers follow body.cc's IsBodyUsed / IsBodyLocked /
  RejectInvalidConsumption, locking and disturbing the stream when the
  body is consumed. CountQueuingStrategy / ByteLengthQueuingStrategy keep
  their highWaterMark and hand out the realm's one native size function.
  Byte sources also support ReadableByteStreamController and BYOB readers.
  The optional StreamPipes module extends ReadableStream with pipeTo and
  pipeThrough and installs the writable and transform interfaces. Its
  Worker script shares the core stream slots in the same bootstrap scope.
  The Window implementation still lacks the async iterator, tee, stream
  transfer, the reader's [ActiveScriptWrappable] root and construction of a
  body from a ReadableStream (`BodyInit` has no ReadableStream member).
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
  argument conversion (`html_canvas_element`). The 2D context is bound
  (`canvas_rendering_context_2d`): `idl/` adds Chromium's
  canvas_rendering_context_2d (CanvasImageSource as a [CrossAreaUnion]
  typedef), the BaseRenderingContext2D and Canvas2DRecorderContext mixins
  (Window getTransform returns a matrix record,
  setTransform takes DOMMatrix2DInit), canvas_rendering_context_2d_settings,
  canvas_gradient, canvas_pattern, text_metrics, image_data (+
  ImageDataSettings, PredefinedColorSpace), each header naming its
  adaptations. getContext('2d', {alpha, desynchronized}) runs
  `GetContext2D` from the facade's `CanvasRenderingContextFactories` port:
  the canvas's existing 2D context, else a context from the Page's
  `DOMBindingsHost::create_canvas_2d` factory door. The context,
  CanvasGradient, CanvasPattern, TextMetrics and ImageData are classed
  native objects of the Window store (the context's identity is its canvas
  element's context owner, a gradient's / pattern's its engine object, so
  getContext and fillStyle return the same wrappers); the facade routes
  their generated members to `PrepareCanvas2DMember` (a continuation run
  with the realm runtime and the Window's Document: CanvasImageSource
  elements resolve to the canvas snapshot or the image's current bitmap)
  and their brand checks to `Implements`. ImageData keeps its pixels
  natively until `data` is first read, then its one Uint8ClampedArray,
  which putImageData reads through `JavaScriptHostRuntime::ReadTypedArray`.
  Unbound: drawFocusIfNeeded, drawElementImage (the mixin is not copied),
  lang / letterSpacing / wordSpacing / fontKerning / fontStretch /
  fontVariantCaps / textRendering, the [RuntimeEnabled] layer, mesh and
  text-cluster members. Path2D is bound (`path_2d`): `idl/` adds
  Chromium's path_2d, canvas_path (the CanvasPath mixin) and the
  core/geometry DOMMatrix2DInit / DOMPointInit dictionaries; Path2D objects
  are native objects of the Window store (`Path2DObject`, a classed
  interface) whose generated members and constructor the facade routes to
  `path_2d::PreparePath2DMember` and whose brand check is
  `path_2d::Implements`. `Path2DBinding` converts the (Path2D or DOMString)
  union, DOMMatrixReadOnly::fromMatrix2D's validation and the roundRect
  radii, and runs the canvas engine's Path2D / CanvasPath (moveTo ...
  ellipse, roundRect, closePath, addPath; the string constructor is
  BuildPathFromString over `foundation::svg_path_string_source`). Gap: an
  object element of roundRect's radii sequence converts through the union's
  number member (the sequence element wire carries no dictionary). It
  depends on `webapi_bindings`, `javascript`, `dom`, `interaction` (the
  store's native object trait) and `canvas`. Wave B1 (routed by the facade, below):
  `idl/` holds Chromium's html_canvas_element (toDataURL and toBlob
  registered by CanvasEncoding), html_canvas_element_module
  (transferControlToOffscreen commented out) and a
  canvas_context_creation_attributes_module subset (only `desynchronized`,
  the member ParseGetContext reads); build.rs binds width / height natively
  (`bindings::CanvasElementBinding`; a setter returns
  `CanvasOperation::Mutate` with the content-attribute mutation) and
  getContext natively since the port pass (`CanvasRenderingContextFactories`,
  the facade's port over the webgl context table; its generated wire is
  `contextId` and the `desynchronized` slot).
- `webapi_webgl` (wave R2): the script face of Blink modules/webgl over the
  `webgl` (gpu) engine facade. It holds the realm's WebGL context wrapper
  table and getContext()'s WebGL branch, behind its `webgl_vertical_slice`
  feature (`context_table`; `webapi/webgl_vertical_slice` forwards to it),
  and the WebGLRenderingContext method / attribute conversion with
  typed-array arguments read through `webapi_bindings::typed_array`
  (`rendering_context`). It depends on `webapi_bindings`, `javascript`,
  `webgl` and `canvas`. Wave B1 (routed by the facade, below):
  `idl/` holds Chromium's webgl_rendering_context_base (createShader /
  getUniformLocation spelled nullable, the TexImageSource texImage2D
  overloads commented out), webgl_rendering_context,
  webgl2_rendering_context(_base) (the WebGL2 overloads of bound WebGL1
  members commented out), webgl_context_attributes and the WebGLBuffer /
  Program / Shader / Texture / UniformLocation / VertexArrayObject files
  (WebGLObject is not copied: it gets no interface object). build.rs binds
  the members `rendering_context` answered: `bindings::WebGLContextBinding`
  implements both context traits (the shared WebGLRenderingContextBase
  members once, `webgl_base_members!`), and WebGL objects become wrappers
  of `context_table::WebGLContexts` (`WrapObject`, `Object`,
  `WrapperInterfaceName`, `Implements`) instead of script objects holding
  an engine id. getActiveUniform / getActiveAttrib /
  getShaderPrecisionFormat are `host` members (their WebGLActiveInfo /
  WebGLShaderPrecisionFormat stay records) and `bindings::CallHostMember`
  answers them through `rendering_context`; getParameter, readPixels and
  drawBuffers are routed in group 9 (below). The interfaces install whatever the feature; the
  feature still gates context creation.
- `webapi_webgpu` (wave B2, routed): the NotSupported surface of Blink
  modules/webgpu over `crates/graphics/gpu/webgpu` (no backend). At the pinned
  revision NavigatorGPU has no RuntimeEnabled flag, so Blink exposes
  `navigator.gpu` whether or not a GPU exists ([SecureContext,
  SameObject]; GPU::gpu creates the Navigator supplement, gpu.cc:136-143),
  and without a usable Dawn control client GPU::RequestAdapterImpl
  resolves `requestAdapter()` with null and never rejects (gpu.cc:250-290,
  183-221). `idl/` holds Chromium's gpu.idl (wgslLanguageFeatures
  commented out: WGSLLanguageFeatures is a setlike, which the generator
  does not support), gpu_request_adapter_options.idl and the
  GPUTextureFormat enum excerpted from gpu_texture_descriptor.idl; build.rs
  binds GPU's requestAdapter and getPreferredCanvasFormat natively
  (`bindings::GPUBinding`: a promise resolved with null from the realm
  runtime; "rgba8unorm" on Android and Linux, "bgra8unorm" elsewhere,
  gpu.cc:399-411). The optional WebGPU module installs the generated
  GPU interface and the readonly Navigator.gpu attribute together.
  Its Window supplement returns the Window's GPU wrapper
  (`webapi_webgpu::window_gpu::
  WindowGPU::GPUWrapper`, [SameObject]); `webapi_webgpu::window_gpu::PrepareGPUMember` dispatches
  the generated operations with the realm runtime and the supplement
  answers brand checks. [SecureContext] is generator metadata (not
  enforced, as for Crypto.randomUUID); the console warnings are not
  reported. GPUAdapter / GPUDevice are not exposed until
  `crates/graphics/gpu/webgpu` has an adapter. Behaviour change (Blink-correct):
  `navigator.gpu` exists, so WebGPU feature detection finds the API and
  `requestAdapter()` resolves null.
- Wave B2 part 2 (routed, see below): the window_webidl.js remainder.
  Events area (`script_event_binding::event_init_events`): ProgressEvent,
  MediaQueryListEvent (interaction's new translated events),
  PageTransitionEvent and HashChangeEvent with their *Init constructors,
  plus `CreateProgressEvent` / `CreateMediaQueryListEvent` for the
  trusted XMLHttpRequest and MediaQueryList dispatches. Fetch area:
  PopStateEvent, ErrorEvent and NavigationCurrentEntryChangeEvent
  (`navigation::NavigationEventBinding`, `DispatchNavigationEvent`),
  NavigateEvent.deferPageSwap and NavigationDeferPageSwapController
  (`NavigationBinding`), TextEncoder / TextDecoder (`encoding`). Html
  area: CloseWatcher (`close_watcher::CloseWatcherBinding`).
  Routed: btoa / atob are generated Window members answered by
  `WindowGlobalBinding` (`base64`, universal_global_scope.cc); the
  Window's Crypto is the Window-owned CRYPTO object (the realm global
  host's same-object `crypto` attribute) of the generated Crypto, whose
  randomUUID is native (`crypto`); getRandomValues is native since group
  4 (below). The bootstrap btoa /
  atob and the plain `crypto` object are gone. ProgressEvent,
  MediaQueryListEvent, PageTransitionEvent and HashChangeEvent are routed:
  their generated interface objects construct through the events area,
  XMLHttpRequest's progress events are trusted ProgressEvents
  (`CreateProgressEvent` with the request's progress; readystatechange
  stays a plain Event), MediaQueryList `change` events are trusted
  MediaQueryListEvents (`CreateMediaQueryListEvent`), and the trusted
  hashchange event's oldURL / newURL are the generated getters (the
  window_webidl.js HashChangeEvent class and the `__navigationHashChange*`
  arms are gone). TextEncoder / TextDecoder are routed: wrappers of the
  document store dispatched by `WindowWrapperStore::DispatchGenerated` through
  `encoding::DispatchEncoding`; encodeInto is native since group 4
  (below). The generator now returns a typed-array result as the
  declared view over the returned buffer (`emit_js`: `new Uint8Array(...)`
  for TextEncoder.encode). Behaviour changes (Blink-correct): every
  WHATWG encoding label and the utf-16 / legacy decoders, fatal and
  ignoreBOM, streaming across decode() calls.
  PopStateEvent, ErrorEvent and NavigationCurrentEntryChangeEvent are
  routed: `bindings::ReceiverInterface` names an Event wrapper's
  translated InterfaceName for them (trusted events have no store object),
  and `WindowWrapperStore::DispatchGenerated` runs `DispatchNavigationEvent` in
  the Window's navigation script invocation with the Window's History;
  their constructors run in the Window's own bindings. NavigateEvent.
  deferPageSwap and NavigationDeferPageSwapController are the generated
  members (the controller has no global property: its interface is
  [RuntimeEnabled]). CloseWatcher is routed: the facade's
  `PrepareCloseWatcherMember` runs the generated constructor (in the
  Window's own bindings) and requestClose / close / destroy through
  `close_watcher::DispatchCloseWatcher` over the Window's store and the
  CloseWatcherHost door; oncancel / onclose are generated EventHandler
  attributes. The window_webidl.js classes, the deferPageSwap override
  and the `__closeWatcher*`, `__navigationPopState*`,
  `__navigationError*`, `__navigationEntryChange*`,
  `__navigationCreateEntryChangeEvent`, `__navigationEventDeferPageSwap`
  and `__navigationControllerRestore` members are gone. PopStateEvent.
  state's [CachedAttribute] is not cached by the binding (a script or
  History state keeps its identity; a deserialized one is new per read).
- Wave B2 part 3 (dom, routed): `webapi_dom/idl/` adds Chromium's
  tree_walker, node_iterator, node_filter, mutation_observer (+ _init),
  mutation_record, xml_serializer, dom_parser, dom_implementation,
  selection, static_range (+ _init) and shadow_root (+ _init) `.idl`
  files (headers name the adaptations); build.rs binds all of them.
  Natives: `traversal` (TreeWalker / NodeIterator over the
  DOM-owned `dom::DOMNodeIteratorHandle`, which
  Document::NodeWillBeRemoved moves; the filter runs through
  `NodeFilterHost`), `mutation_observer_binding` (over
  `DOMNativeMutationObservers`, which delivers generated observers
  natively through `ScriptMutationObserverHost`), `dom_parsing`
  (XMLSerializer, DOMImplementation with the DOM owner's
  kCreateDocumentType / kCreateXMLDocument mutations),
  `selection_binding` (over `SelectionHost`), `static_range` and
  `shadow_root_binding` (ShadowRoot and Element.attachShadow /
  shadowRoot on `NodeBinding`). Non-node objects live in the facade's
  store through `wrappers::DOMWrapperStore`: the facade's
  `dom_bindings/dom_objects` implements it over the Window's native
  wrapper store, routes the generated getters / setters / operations /
  constructors, Document.createTreeWalker / createNodeIterator /
  implementation ([SameObject] per Document) and getSelection (the
  document's one Selection; window.idl's getSelection is a host member
  of the generated Window since group 4),
  runs TreeWalker / NodeIterator operations as a continuation whose
  `NodeFilterHost` calls the filter in the current script invocation,
  binds the MutationObserver delivery host (record wrappers, exception
  report) and roots an observing MutationObserver's wrapper until
  disconnect (Blink's registrations trace the observer). Only a Selection
  receiver resolves the Window's frame through the borrowed `DOMSelectionHost`.
  The adapter uses that frame for the whole member call and lends the Range
  wrappers from its DOM area. The
  dom_webidl.js ShadowRoot / attachShadow / shadowRoot, StaticRange,
  TreeWalker, XMLSerializer, MutationObserver / MutationRecord and
  implementation blocks, the window_webidl.js Selection and the facade's
  `__mutation*` / `__selection*` arms are gone; NodeFilter's constants
  object stays script (the generator binds a callback interface only as an
  argument type). DOMParser is bound since: parseFromString records a
  `kParseFromString` mutation whose new Document the Page's parser service
  (`html_parser::dom_parser`) builds in the same arena (Document::
  SetContentFromDOMParser). Behaviour changes (Blink-correct):
  NodeIterator, Selection's full DomSelection surface (extend,
  setBaseAndExtent, containsNode, collapseToStart / End, direction, ...),
  DOMImplementation.createDocumentType / createDocument / hasFeature,
  attachShadow's host-name and already-attached checks, MutationObserver
  option validation messages, TreeWalker / NodeIterator filter recursion
  (InvalidStateError) and whatToShow over the native node type; the
  TreeWalker / NodeIterator `filter` attribute returns the callback
  function the generated conversion made (a callback interface object
  reads back as its acceptNode wrapper).
  Wave B2 group 2 (the prepared window remainder below). Routed: the
  DOMException codes, Storage, messaging, requestIdleCallback (the
  group 2a-2d entries at the end of this list) and, in group 3, the
  Performance family (group 3e below); Intersection / ResizeObserver are
  routed in group 6 (below). Still prepared, not routed (window_webidl.js
  answers script): CustomElementRegistry (the realm half,
  `CustomElementScriptRegistry`, needs property reads that run author
  getters through the runtime; see group 6).
  - Window area: `performance` (Blink's Performance entry owner as
    `PerformanceTimeline`: User Timing maps, resource and 150-entry Event
    Timing buffers, first-input, dropped counts, PerformanceObserver
    registration and a delivery-task request; PerformanceEntry / Mark /
    Measure / EventTiming, PerformanceObserver(EntryList) and the
    generated `Performance*Impl` traits over a `PerformanceWrapperStore`;
    routed in group 3e);
    `scripted_idle_task_controller` (requestIdleCallback /
    cancelIdleCallback as generated Window members, IdleDeadline; routed
    in group 2d); `storage` (in-memory localStorage / sessionStorage areas
    with Blink's quota; routed in group 2b).
    Observer delivery follows Blink: a zero-delay kPerformanceTimeline
    task, not the bootstrap's microtask.
  - Fetch area: `messaging` (same-realm MessageChannel / MessagePort over
    the Window store, accept tasks the facade posts per queued message;
    MessageEvent over interaction's new `core::events::message_event`).
  - Dom area: `observers` (IntersectionObserver / ResizeObserver and
    their entries over the value roots, behind the `ObserverHost` store
    trait the facade implements; routed in group 6) and `dom_exception` (kDOMExceptionEntryTable, legacy codes,
    DOMException::Create).
    Routed (group 2a): the facade's native DOMException record takes its
    legacy code from `dom_exception::FindLegacyErrorCode` (its own code
    table is gone). The interface itself is generated since group 4
    (below).
  - Storage (routed, group 2b): Window.localStorage / sessionStorage are
    host members of the generated Window (window_local_storage.idl,
    window_session_storage.idl). The facade keeps both `storage` areas in
    the Window's wrapper store (`webapi_window::window_members`); the first read
    creates the area's one wrapper with Storage's named-property
    interceptor (StorageArea::AnonymousNamedGetter / Setter,
    NamedPropertyQuery; the runtime's new `HostNamedSetterConversion::
    DOMString` converts the assigned value), and the generated members
    dispatch `storage::DispatchStorage`. The window_webidl.js Storage
    class is gone. Behaviour changes (Blink-correct): `storage.key = v`
    and `storage.key` read and write items, Storage is not constructible,
    members brand-check their receiver, a 10 MiB per-area quota throws
    QuotaExceededError. Not yet: `delete storage.key` and own-key
    enumeration (the interceptor has no deleter / enumerator).
  - MessageChannel / MessagePort / MessageEvent (routed, group 2c): the
    fetch area's `messaging` behind `WindowWrapperStore::
    DispatchMessagingGenerated` (`webapi_fetch::window_fetch`) in the
    Window's script invocation; `new MessageChannel()` / `new
    MessageEvent()` are Window supplement constructors in the Window's
    store; a trusted MessageEvent is a fetch-area receiver by its
    InterfaceName. postMessage / start / close return `MessagingTasks`
    that the facade posts on the Window's posted-message task source
    (`BindPostedMessageTaskRunner`, the Window host task queue): one
    accept task per message dispatches the trusted event at the port,
    and a closed peer's OnConnectionError. Setting onmessage (a generated
    EventHandler attribute) starts the port; a started, entangled port
    roots its wrapper (HasPendingActivity). The window_webidl.js classes
    and the realm global's `__queueTask` are gone. Behaviour changes
    (Blink-correct): structured clone through SerializedScriptValue,
    DataCloneError for transfer lists ("contains the source port" first),
    trusted message events with MessageEvent's own attributes,
    MessagePort is not constructible, initMessageEvent exists.
  - Window.postMessage (a host member of the generated Window): the
    facade's `dom_bindings::window_post_message` (DOMWindow::postMessage /
    DoPostMessage) serializes in the call's invocation, computes the
    target origin ("*", "/", or a URL's origin; SyntaxError when opaque)
    and schedules the trusted MessageEvent through
    `WindowFetch::ScheduleWindowPostMessage` on the target Window's
    posted-message task source, where the intended target origin is
    checked against the Window's current origin. The incumbent (source)
    Window is the Page's `read_post_message_source` door: the frame whose
    realm is `JavaScriptHostRuntime::IncumbentRealmIdentity`. A
    MessageEvent's `source` crosses as itself (another realm's global or a
    WindowProxy). Not yet: transfer lists (DataCloneError),
    includeUserActivation, capability delegation.
  - requestIdleCallback (routed, group 2d): requestIdleCallback /
    cancelIdleCallback are the generated Window members over the
    Window's `ScriptedIdleTaskController` (`WindowJavaScriptBindings::
    idle`). The Window task turn runs a due timeout task (kIdleTask) as a
    task and, when no other task source has a runnable task (an idle
    period), the next scheduler idle task with a deadline of the next
    timer / fallback frame, at most 50 ms away; `NextTaskDeadline` wakes
    for both. The IdleDeadline argument is a wrapper of the Window's store
    (`SetIdleDeadlineWrapper`, the DOM bindings' `WrapIdleDeadline`) whose
    generated members the facade dispatches. The window_webidl.js
    setTimeout shim is gone. Behaviour changes (Blink-correct): callbacks
    run in idle periods after other ready tasks instead of as 1 ms timers,
    `timeout` schedules a real timeout task (didTimeout true only then),
    timeRemaining() is the period's remaining time clamped to 100 us,
    IdleDeadline is a branded platform object, ids are Blink's.
  - Performance (routed, group 3e): the Window-owned PERFORMANCE object
    is gone. The Window store owns the native `Performance` object
    (`WindowAreaState`, `webapi_window::window_members`). Its EventTarget is
    created on the first `performance` read. The runtime caches its wrapper
    as a same-object attribute. The optional `PerformanceTimeline` owns
    the entry buffers and registered observers. Performance,
    PerformanceEntry / Mark / Measure / EventTiming and
    PerformanceObserver(EntryList) are the generated interfaces;
    entries, observers and entry lists are wrappers of the store (one per
    native identity), and `PreparePerformanceMember` runs the generated
    getters, operations, `new PerformanceMark()` / `new
    PerformanceObserver()` (Window supplement constructors) and the static
    `PerformanceObserver.supportedEntryTypes` (the generator now installs
    static attributes: a FrozenArray is frozen, a [SameObject] one cached)
    in the Window's script invocation through
    `webapi_window::performance::DispatchPerformance`. `performance.now()`
    keeps its fast path: window_webidl.js installs the realm global host's
    native number operation (`__performanceNow`, no host dispatch) as
    Performance.prototype.now, and a `timing` accessor (receiver-checked
    by the generated timeOrigin getter) over the realm global host's
    `__performanceTiming`, the Window-owned PERFORMANCE_TIMING object (its
    attributes read the time origin; a member of the store cannot name a
    global-namespace object). The Performance wrapper is rooted for the
    context's lifetime and references every buffered entry's wrapper
    (Performance::Trace, published incrementally from the timeline's
    `TakeTraceChanges`), so a buffered entry keeps its wrapper. WindowPerformance's ready Event
    Timing entries are reported natively (`EventTimingReporter` ->
    `ReportEventTimingRecord`: first-input, the 150-entry buffer and the
    observers), and XMLHttpRequest and fetch() loads add their resource
    timing entries ("xmlhttprequest" / "fetch") from the networking task.
    A started delivery timer posts one Performance::
    DeliverObservationsTimerFired task on the Window's task source
    (TaskType::kPerformanceTimeline, `BindPerformanceTimelineTaskRunner`),
    which invokes each active observer's callback with (entries,
    observer, {droppedEntriesCount}) and `this` the observer, reporting
    exceptions; a registered observer's wrapper is rooted
    (HasPendingActivity) until disconnect or teardown. The window_webidl.js
    timeline, Performance shim, PerformanceObserver / EntryList /
    EventTiming classes, `__bindEventTiming`, `__performanceTimeOrigin` and
    `__xmlHttpRequestResourceTiming` are gone.
    Behaviour changes (Blink-correct): User Timing follows
    performance_user_timing.cc (mark options with startTime and a
    structured-cloned detail, measure options and argument validation,
    PerformanceTiming names, SyntaxError for a missing mark, per-name
    clears), entries are branded PerformanceMark / PerformanceMeasure /
    PerformanceEntry objects with toJSON, getEntries merges by start
    time, observers validate type / entryTypes and deliver in a task (not
    a microtask) with droppedEntriesCount on the first delivery,
    supportedEntryTypes is Blink's list, the Event Timing target is the
    node when it was connected at report time, fetch() loads have
    resource entries. Not yet: PerformanceResourceTiming's own members
    (resource entries are plain PerformanceEntry wrappers),
    PerformanceNavigationTiming / paint entries, the secondary resource
    buffer and `resourcetimingbufferfull`.
  - Group 4 (routed): the window_webidl.js DOMException, Crypto.
    getRandomValues, TextEncoder.encodeInto, CSS, FormDataEvent,
    getSelection and Window scroll blocks are gone. Generator
    (`webidl_codegen`): a `namespace` lowers to an interface whose
    operations are static (`emit_js` installs a namespace object through
    `idlNamespace`; its operations cross as `__idlStatic`); a member with
    the Rechrom adaptation [ViewReference] passes its buffer views as the
    views themselves (`idlBufferView` -> `R::IDLBufferView`), which the
    implementation reads and fills through the runtime's new
    `TypedArrayInfo` / `WriteTypedArray`; a promise-returning operation
    turns its exceptions into a rejected promise (Web IDL 3.7.7,
    `idlRejected`); DOMException.prototype inherits %Error.prototype%.
    DOMException (webapi_dom dom_exception.idl, `DOMExceptionImpl` over
    the facade's native record; the constructor captures the stack) is the
    realm's interface object, so the DOM bootstrap's own throws construct
    it. Crypto.getRandomValues (crypto.cc:50-74) and TextEncoder.encodeInto
    (text_encoder.cc:90-103) are [ViewReference] operations filling the
    caller's view natively. CSS (webapi_css css.idl, `css_namespace`):
    supports(property, value) parses into an empty declaration
    (`style::CSSSupportsPropertyValue`), supports(conditionText) runs
    CSSSupportsParser over the wrapped condition
    (`style::CSSSupportsCondition`), escape is SerializeIdentifier.
    window.getSelection is a host member of the generated Window answered
    by the realm global host with the document's (rooted) Selection
    wrapper; Document.getSelection comes from a trimmed
    document_or_shadow_root.idl. FormDataEvent (webapi_fetch
    `form_data_event`) constructs interaction's FormDataEvent and traces
    its FormData. Window scroll / scrollTo / scrollBy (ScrollToOptions,
    ScrollResult) are `WindowGlobalBinding` members: LocalDOMWindow::
    scrollTo / scrollBy through the DOM bindings' viewport scroll doors,
    resolving a ScrollPromiseResolver promise on the Window's host task
    source. The realm global's `__randomHex` / `__queueScrollCompletion`
    and the facade's `__createDOMException`, `__domException*`,
    `cssSupports`, `__selectionObject` and `__formDataEvent*` members are
    gone. Behaviour changes (Blink-correct): CSS.supports uses the real
    property and @supports parsers; promise-returning operations reject
    instead of throwing; scrollTo(number) rejects (ScrollToOptions
    conversion); document.getSelection exists. Not routed:
    DOMException is not [Serializable] in structured clone yet.
  - Group 6 (routed): Element scroll / scrollTo / scrollBy, Intersection
    / ResizeObserver and their entries; the dom_webidl.js Element scroll
    block and the window_webidl.js observer classes, `__observerControllers`
    and `__browserUpdate*Observations` are gone.
    Element.scroll / scrollTo / scrollBy are generated host members of
    Element (webapi_dom copies scroll_options.idl, scroll_to_options.idl,
    scroll_result.idl): the facade's `PrepareElementScroll` reads the
    overload (`geometry::ReadElementScroll`) and runs Element::ScrollTo /
    scrollBy (element.cc:2890-2967): the scrolling element's scroll is the
    viewport's (ScrollFrameTo / ScrollFrameBy through the viewport scroll
    door), any other element's is `geometry::ScrollElementBox`
    (ScrollLayoutBoxTo / By, element.cc:2985-3091: replaced or displaced
    members in zoomed pixels, NormalizeNonFiniteScroll, clamped to the
    scroll range, one write through the element scroll door, nothing for a
    box that cannot scroll). The promise resolves {interrupted: false} in a
    task of the Window's host task queue (`WindowWrapperStore::
    PostWindowTask`).
    The observers (`webapi_dom::observers`) are NativeDOMObject wrappers of
    the Window store, which implements the area's `ObserverHost` store
    trait over its `WindowObservers` state (the Page's `ObserverTargets`
    door, the Window's ResizeObserverController, the delivering step's
    runtime). The Page's door (`browser::page::local_frame_intersection::
    FrameObserverTargets`, root and child frames) gives an Element's
    canonical IntersectionObserver target (the lazy frames' targets) and
    the Document's controller environment (`EnsureIntersectionController`),
    and a `FrameResizeTarget` whose geometry is read from the resident
    LayoutObject (`LayoutNode::ResizeObserverGeometry`), whose depth and
    locked-subtree facts come from the DOM. IntersectionObserver delivers
    as V8IntersectionObserverDelegate (kPostTaskToDeliver,
    v8_intersection_observer_delegate.h:33-35): the Page's post-lifecycle
    `UpdateIntersections` computes, the controller posts
    DeliverNotifications on the frame domain's intersection task source,
    and the root Window runs it with its runtime lent
    (`WebApiEngine::WithObserverRuntime`); a child frame's callbacks run in
    a task of their Window. ResizeObserver follows LocalFrameView::
    NotifyResizeObservers (local_frame_view.cc:2242-2280): after each
    lifecycle the Page's `RunResizeObserverSteps` calls
    `WebApiEngine::NotifyResizeObservers` (deeper-than-last-depth gather,
    synchronous delivery) and re-runs the lifecycle while it delivers, then
    ClearResizeObserverLimit; the loop-limit error "ResizeObserver loop
    completed with undelivered notifications." is reported once and the
    next frame scheduled. Entry rects are DOMRectReadOnly wrappers of
    `geometry` (a new one per IntersectionObserverEntry read; a
    ResizeObserverEntry's one `content_rect_`, traced with its sizes). An
    observing observer's wrapper is rooted. ResizeObserverSize's
    [RuntimeEnabled=ResizeObserverRouted] adaptation is gone; the
    IntersectionObserverController delivers pending observers in
    scheduling order (its HeapLinkedHashSet).
    Behaviour changes (Blink-correct): element scroll methods return
    promises, convert ScrollToOptions (TypeError for a bad behavior or a
    number dictionary), clamp in one programmatic scroll and route the
    scrolling element to the viewport; intersections are LayoutNG's
    (clips, scroll containers, explicit roots, thresholds, rootMargin
    percentages, isVisible / delay / trackVisibility / scrollMargin
    members), delivered in a task after the lifecycle; resize sizes are
    the LayoutObject's (logical content / border / device-pixel boxes, SVG
    bounding boxes), delivered synchronously in the rendering steps with
    the depth limit; IntersectionObserverEntry / ResizeObserverEntry /
    ResizeObserverSize are branded platform objects. Limits: a script
    IntersectionObserver whose geometry needs a mechanism the layout
    translation does not provide yet (cross-frame implicit root, precise
    clip-path / mask clips, SVG replaced-content transforms, visibility
    hit tests) gets a non-intersecting geometry (traced as
    `IntersectionObserver.RequiredMechanism`) instead of a Page error;
    element smooth scrolls are instant (the element scroll door has no
    animation); the loop-limit error goes through the realm's error
    channel (Rechrom dispatches no Window ErrorEvent for reported errors);
    a child frame's ResizeObservers are not notified (only the root
    Window's rendering steps run them); the lifecycle re-run after a
    resize delivery also paints. Not routed: CustomElementRegistry (the
    realm half needs IsConstructor, @@iterator-based sequence<DOMString>
    conversion of observedAttributes / disabledFeatures through the
    runtime, and the reaction drain with upgrade construction, which
    still lives in the bootstrap with the definitions' script handles).
  - Group 7a (routed): the HTML element interfaces, ValidityState,
    Image() / Audio(), NodeList / HTMLCollection / HTMLOptionsCollection,
    SVGElement / SVGGraphicsElement / SVGGeometryElement / SVGPathElement
    / MathMLElement, Element.requestFullscreen / Document.exitFullscreen
    and WebGLObject are generated; dom_webidl.js's hand-written element
    classes, the text-control selection block, the generic HTMLElement
    reflection loops, the event-handler loops, the popover / fullscreen /
    focus / blur / Image / ValidityState / form blocks, the collection
    classes and their `item` / `namedItem` wrappers and the WebGLObject
    placeholder are gone.
    Generator (`webidl_codegen`): with `GenerateReflectingBindings` a
    natively bound [Reflect] attribute of type DOMString / USVString
    ([URL]: Element::GetURLAttribute), boolean, long or unsigned long gets
    default `<Name>Impl` methods over the new `webapi_bindings::idl::
    Reflection` supertrait (FastGetAttribute / setAttribute /
    SetBooleanAttribute / Get(Unsigned)IntegralAttribute with
    ParseHTML(NonNegative)Integer; [Reflect=accept_charset] names
    `accept-charset`); a reflection with a keyword set ([ReflectEmpty] /
    [ReflectInvalid] / [ReflectMissing]; the copied files drop the
    ReflectOnly lists weedle2 cannot parse) stays an implementation method
    (`HTMLElementBinding::ReflectEnumerated`). [LegacyFactoryFunction=
    Name(...)] (Web IDL 3.7.2) lowers to `Interface::factory`: bound by
    naming the function, it is a `<Name>Impl` method and a `(Construct,
    "Name")` dispatch arm, and `emit_js` installs the constructor-only
    global function whose `prototype` is the interface prototype object
    (non-writable), crossing as `__idlConstruct` with the function's name.
    Html area (`webapi_html`, Blink core/html): `idl/` gains
    html_element (with GlobalEventHandlers, DocumentAndElementEventHandlers
    and HTMLOrSVGOrMathMLElement), html_text_area_element,
    html_button_element, html_form_element, html_label_element,
    html_pre_element, html_script_element, html_style_element,
    html_link_element, html_meta_element, html_iframe_element,
    html_template_element, html_slot_element, html_heading_element,
    html_div_element, html_li_element, html_anchor_element (with
    (HTML)HyperlinkElementUtils), html_media_element, html_video_element,
    html_audio_element, html_options_collection, validity_state and the
    focus / popover / assigned-nodes option dictionaries, each trimmed to
    the bound members (headers name the adaptations). `HTMLElementBinding`
    implements `Reflection` (`CompleteURL` over the document's base URL)
    and the new impl modules: `html_element` (dir, hidden, the popover
    attribute and showPopover / hidePopover / togglePopover over the DOM's
    popover lifecycle, nonce), `form_controls` (HTMLTextAreaElement cols /
    rows / type / defaultValue / value / textLength / validity members,
    HTMLButtonElement type and HTMLFormControlElement formAction /
    formEnctype / formMethod, HTMLFormElement action / enctype / encoding /
    method / autocomplete, HTMLLabelElement control / form, and
    requestSubmit's submitter checks `CheckSubmitter`), `input_element`
    (now type, src, the form submission attributes and the selection
    members), `anchor_element` (href / origin / protocol ... hash and their
    setters through `url::quirks`), `media_element` (no media pipeline:
    NETWORK_EMPTY, HAVE_NOTHING, NaN duration, canPlayType "";
    videoWidth / videoHeight from the DOM's retained frame),
    `simple_elements` (script / link / iframe / template keyword
    reflections, script text, slot assignedNodes / assignedElements /
    assign), `image_element` (Image()) and Audio(). Two new deferred
    operations: `HTMLOperation::MutateAll` (a factory's create + attribute
    mutations) and `HTMLOperation::TextSelection` (`text_control_selection`,
    where `TextControlSelectionHost` borrows the frame and Document for
    one call). `select()` sets the range and focuses the control in one
    script invocation. `setRangeText()` shares the old UTF-16 value while
    building the replacement and releases it before dispatching the mutation.
    `validity_state`: one
    `NativeValidityState` per control (`ValidityStates`, held by the
    facade, wrapped by the Window's store), whose generated flags answer
    `HTMLOperation::FormValidation` on the control; ElementInternals.validity
    asks for the same object (`__validityState`).
    The facade answers the HTML host members: HTMLElement's offsetTop /
    Left / Width / Height (the metric door), focus / blur (the focus door),
    `validity`, HTMLFormElement elements / length (the form-controls
    collection), submit / requestSubmit (the frame's submission engine),
    reset (the same `IFormResetEngine` used by native reset controls),
    HTMLIFrameElement sandbox (its DOMTokenList) and
    contentWindow / contentDocument (`PrepareInvocation` over the generated
    getter call), the realm global's Window parent / top / frameElement
    (`PrepareInvocation` over the global read; all five answer through the
    Page's `read_frame` door: a same-origin Window is its own global, a
    cross-origin one its frame's WindowProxy), HTMLTemplateElement
    content, and `IDLConstruct` runs
    `webapi_html::bindings::ConstructFactory` for Image / Audio.
    Dom area: `idl/` gains svg_element, svg_graphics_element,
    svg_geometry_element, svg_path_element, mathml_element,
    element_fullscreen, document_fullscreen, fullscreen_options,
    node_list, html_collection and the event-handler / focus mixins, so
    Document, SVGElement and MathMLElement get the generated
    GlobalEventHandlers attributes and Element / Document the fullscreen
    event handlers. For path elements, getTotalLength and getPointAtLength
    call the DOM's `SVGPathQuery` over normalized path segments. The facade
    creates the detached SVGPoint in the Window store.
    requestFullscreen / exitFullscreen are host members answered by the
    facade's `fullscreen.rs`: the DOM owner's fullscreen stack, then a
    Window task fires `fullscreenchange` (or `fullscreenerror`; bubbles,
    composed) at the element through the bootstrap's
    `__fireFullscreenEvent` and resolves the promise (or rejects it with a
    TypeError). NodeList / HTMLCollection / HTMLOptionsCollection are
    generated with host members over the facade's live collection table
    (`CollectionInterfaceName`); NodeList's value iterator and
    HTMLCollection's @@iterator are %Array.prototype%'s. Webgl area:
    webgl_object.idl is bound (WebGLObject has an interface object; every
    object wrapper implements it).
    Behaviour changes (Blink-correct): reflected attributes live on their
    interfaces only (a span has no name / type / src / href; fieldset,
    object, source, ... lose the generic reflections until their
    interfaces are generated), [URL] attributes are completed (img.src,
    link.href, script.src, iframe.src, ...), input.type is the input
    type's keyword, form method / enctype / button type / formMethod /
    formEnctype are their parsed keywords, form.action and
    formAction default to the document URL, keyword-limited attributes
    (popover, crossOrigin, referrerPolicy, as, loading, fetchPriority,
    shadowRootMode, autocomplete) read their canonical values, hidden
    takes the boolean / number / "until-found" union, dir reads only valid
    values; HTMLElement / Document / SVGElement / MathMLElement carry every
    GlobalEventHandlers attribute (not 16), Element / Document the
    fullscreen ones; togglePopover exists; requestFullscreen settles its
    promise and fires its event at the element in a task (rejecting with a
    TypeError instead of throwing); Image() / Audio() are legacy factory
    functions (Image.prototype.constructor is HTMLImageElement, a call
    without new throws, width / height are content attributes); selection
    getters on a non-text input read null and its setters throw
    InvalidStateError; ValidityState objects are platform objects;
    requestSubmit's checks follow html_form_element.cc; NodeList /
    HTMLCollection are platform-object interfaces with brand checks.
    Limits: select() does not focus the control; script.async ignores the
    loader's force-async flag; nonce reflects the content attribute (no
    hidden nonce slot); media play / pause / paused stay bootstrap script
    (no media pipeline); requestFullscreen needs no user activation and
    togglePopover returns the requested state (the DOM's transition may
    still cancel it); HTMLOptionsCollection's length setter, add, remove,
    selectedIndex and indexed setter, labels, click(), innerText,
    tabIndex, dataset and the LinkStyle `sheet` are not generated.
  - Group 7b (routed): the remaining HTML element interfaces, tabIndex,
    autocomplete, labels, LinkStyle `sheet`, ElementInternals /
    CustomStateSet, CSSStyleRule, the inline `style` slot and
    getComputedStyle, MouseEvent fromElement / toElement, the Window's
    history / navigation getters and the Window-owned objects' prototypes
    are generated; the Web IDL runtime moved to `idl_runtime.js`.
    Generator (`webidl_codegen`): the Rechrom adaptation [CrossAreaUnion]
    on a union type tells its other areas' interface members apart by their
    runtime brand (`hasInterface`) and passes them through (ElementInternals'
    ControlValue: File / FormData); a callback interface with constants
    gets a legacy callback interface object (Web IDL 3.10: NodeFilter, a
    non-constructible function with the constants); HTMLConstructor local
    names for the new interfaces. A [RaisesException] attribute getter's
    DOMException is now thrown (the facade's AttributeGetter turns the
    `{exceptionName, message}` record into the realm's DOMException).
    Html area (`webapi_html`): `idl/` gains html_area_element,
    html_base_element, html_body_element, html_br_element,
    html_data_element, html_data_list_element, html_dlist_element,
    html_embed_element, html_field_set_element, html_font_element,
    html_head_element, html_hr_element, html_html_element,
    html_legend_element, html_map_element, html_menu_element,
    html_meter_element, html_mod_element, html_object_element,
    html_olist_element, html_opt_group_element, html_output_element,
    html_paragraph_element, html_param_element, html_picture_element,
    html_progress_element, html_quote_element, html_source_element,
    html_span_element, the table element interfaces, html_time_element,
    html_title_element, html_track_element, html_ulist_element,
    element_internals, custom_state_set, validity_state_flags and
    element_css_inline_style (headers name the adaptations); the facade's
    `PrototypeFor` maps every tag html_tag_names.json5 gives one of these
    interfaces. `other_elements` implements the non-[Reflect] members
    (fieldset / object / output constraint validation and form owner,
    legend.form, base.href over the document's fallback base URL,
    source.type, ol.start, title.text, track.kind / readyState, col.span,
    td.colSpan / rowSpan / scope, meter's and progress's clamped doubles
    with ParseHTMLFloatingPointNumber / SerializeForNumberType, output's
    value and defaultValue); HTMLAreaElement shares the anchor's URL
    decomposition (`anchor_element::hyperlink_element_utils!`).
    HTMLElement.tabIndex is Element::tabIndex with the spec's default
    (`html_element`), input / select / textarea `autocomplete` is
    HTMLFormControlElementWithState::IDLExposedAutofillValue
    (`form_controls`). Host members the facade answers: the labelable
    elements' `labels` (the live LabelsNodeList), HTMLStyleElement /
    HTMLLinkElement `sheet` (the owner's sheet in Document::StyleSheets),
    fieldset / object / output `validity`, HTMLElement.attachInternals and
    `style`. ElementInternals and CustomStateSet (`element_internals`)
    are wrappers of the Window's store (`ElementInternalsObjects`, one per
    target element); setFormValue / form / setValidity are native over the
    DOM owner's ElementInternals data, validity / labels / states /
    shadowRoot / willValidate / validationMessage / checkValidity /
    reportValidity are facade host members over the target element (the
    form-associated NotSupportedError first). CustomStateSet's setlike is
    spelled out in the copied IDL (size / has / add / delete / clear and a
    value iterable; the generator has no setlike yet). The `__internals*`,
    `__validityState` and `__shadowRootForInternals` host members are gone.
    Css area: css_style_rule.idl is bound (selectorText, readonly: the
    projected rule's selector is not mutable from script yet); the facade's
    `PrepareStyleDeclaration` creates an element's inline or computed
    declaration's interceptor wrapper once (the runtime keeps it as the
    id's wrapper, `CSSWrapperTable::MarkInterceptorCreated`) for the
    generated `style` getter of HTMLElement / SVGElement / MathMLElement
    ([PutForwards=cssText]) and Window.getComputedStyle (a host member of
    the generated Window); `__cssStyleDeclarationCreate` /
    `__cssComputedStyleCreate` are gone. Events area: MouseEvent
    fromElement / toElement are native (mouse_event.cc; the copied IDL
    makes them nullable). Dom area: ProcessingInstruction.sheet (null),
    Document activeElement / fullscreenElement / fullscreenEnabled /
    fullscreen are generated (host members over the existing getters).
    Window area: `history` and `navigation` are host members of the
    generated Window answered by the Window store's navigation entry
    points; the realm global host's `PrototypeFor` gives Location,
    Navigator, Screen, PluginArray, MimeTypeArray and Crypto their
    generated prototypes (`InterfacePrototypeSource`), so the bootstrap's
    setPrototypeOf calls are gone (Performance already had its prototype
    from the store). `idl_runtime.js` holds the Web IDL runtime (host entry
    points, brand checks, installers, conversions) spliced at the DOM
    bootstrap's `/*@idl-runtime@*/` marker.
    Behaviour changes (Blink-correct): every parser-created element with
    its own Blink interface has it (`Object.prototype.toString`,
    instanceof, the reflections: fieldset.name / disabled, object.data /
    type / name, source.src / type, embed.src, area.href decomposition, ...;
    the pre-7a generic name / type / src / href / ... reflections are
    back on the interfaces that declare them), [URL] reflections complete,
    tabIndex defaults (0 for focusable controls, -1 otherwise),
    autocomplete is the IDL-exposed autofill value, `labels` exist, `style`
    lives on HTMLElement / SVGElement / MathMLElement (not Element),
    ElementInternals / CustomStateSet are branded platform objects with
    Blink's NotSupportedError for non-form-associated targets,
    CSSStyleRule is a generated interface with brand checks, MouseEvent
    fromElement / toElement follow mouse_event.cc. Found, not fixed (pre-existing; the first reproduces on a Nov 28
    binary): the hand-written DataTransferItemList / FileList wrappers
    answer `length` / `add` through the host property path and throw "host
    object no longer exists" (indexed reads work); a ValidityState wrapper
    read again after its first wrapper object was dropped within one
    expression (`i.validity.valid; String(i.validity)`) reports
    Object.prototype. Limits: output's
    value-mode flag is not kept (defaultValue reads the text content);
    getComputedStyle returns one declaration per element (Blink's
    [NewObject] creates one per call). HTMLUnknownElement,
    HTMLFrameSetElement, HTMLFrameElement, HTMLMarqueeElement and
    HTMLDirectoryElement are not generated (their tags keep HTMLElement);
    click(), innerText / outerText, dataset (needs a named-property
    deleter / enumerator in the runtime), HTMLOptionsCollection's mutators,
    table / select collections (rows, cells, tBodies, areas, options of
    datalist) are not generated.
  - Group 8 (routed, the end of B2): the javascript runtime gained
    IsConstructor, ToBoolean, Construct (native [[Construct]] with a
    new.target), GetPropertyWithKey / WellKnownSymbol (symbol-keyed reads),
    IterateSequence (Web IDL sequences over the iterator protocol, Blink
    ScriptIterator order), SetPrototype, CreateFrozenArray and named
    property deleters / enumerators (Storage and DOMStringMap); a wrapper the
    collector freed is reported to its host before the next host call
    answers (the ValidityState / DataTransfer re-read bug). Html area:
    CustomElementRegistry (`customElements`, a Window store object) with
    define / get / getName / whenDefined / upgrade, the reactions
    (InvokeReactions, Definition::Upgrade with the construction stack,
    Run*Callback), the backup element queue microtask, the createElement
    upgrade and [HTMLConstructor] (`new MyElement()` creates the element);
    HTMLMediaElement paused / play (NotSupportedError) / pause. Events area:
    InputEvent, DataTransfer, DataTransferItemList (webidl_codegen binds an
    unnamed indexed getter with [ImplementedAs]), DataTransferItem,
    FileList, InputDeviceCapabilities; DataTransfer.types is a cached
    FrozenArray host member, setDragImage the facade's; Document.createEvent
    (`CreateEventForDocument`). Dom area: DOMStringMap and `dataset`
    (`webapi_dom::dataset`, the facade's named-property wrapper),
    Document.execCommand (host member; its value is a [CrossAreaUnion]).
    Window area: PerformanceTiming (the Window-owned PERFORMANCE_TIMING
    object) and Performance.timing, Window.trustedTypes and customElements
    host members. NavigateEvent's Event attributes read its native base
    event. dom_webidl.js and window_webidl.js are deleted: the DOM bootstrap
    is the Web IDL runtime, the generated sources, `pending_webidl.js` and
    `idlCompleteBootstrap` (the host's captures of original members,
    fetch()'s Request construction, the fullscreen event and the
    Performance.now fast path).
- The facade routes the canvas and WebGL generated bindings (routed in
  phase B): `lib.rs` `DOMBootstrapSource` installs
  `webapi_canvas::bindings::BOOTSTRAP_SOURCE` at dom_webidl.js's
  `/*@webidl-generated:canvas@*/` marker and
  `webapi_webgl::bindings::BOOTSTRAP_SOURCE` at `/*@webidl-generated:webgl@*/`
  (since group 7a with the generated WebGLObject the object interfaces
  extend). The hand-written HTMLCanvasElement, the WebGL object
  and context classes, their helpers and constants are gone (the last
  WebGL script, getParameter / `__snapshot` / drawBuffers, left in group 9).
  `GeneratedBindings` registers `IDLArea::Canvas` (a node area, `Rank` 2
  like Html: `NodeImplements` -> `webapi_canvas::bindings::Implements`,
  `DispatchGeneratedMember` -> `webapi_canvas::bindings::Dispatch` as
  `GeneratedOperation::Canvas`, whose `CanvasOperation::Mutate` mutation
  `RunGenerated` emits). The optional WebGL module registers the
  context factory and its wrapper table through `CanvasContexts`.
  getContext, receiver checks and generated member calls use this
  Document's table. `PrototypeFor` and `UsesOrdinaryProperties` use
  `WrapperInterfaceName`, so object wrappers get their generated
  prototypes; the `call` arm at a WebGL context runs
  `webapi_webgl::bindings::Dispatch` and then `CallHostMember`. The
  facade also keeps the Page's `CanvasDirtyHandler` and
  `SnapshotCanvasPaintResources`. Behaviour changes (Blink-correct):
  the WebGL contexts no longer extend EventTarget and WebGL2RenderingContext
  no longer extends WebGLRenderingContext; WebGL objects are native
  wrappers (no `_id`); the width / height setters store the default for
  values outside the 31-bit canvas range, and every conversion is the
  generated Web IDL one.
- `webapi_html` (wave R2): Blink core/html native implementations on the
  existing glue. It holds the HTMLImageElement reads (`image`), the form
  control value / checked / indeterminate / option selected reads and
  writes (`forms`, returning the `DOMMutation` the facade emits), the
  constraint-validation bindings and the UA pattern engine
  (`form_validation`; `webapi::form_validation` re-exports it), the
  HTMLDialogElement showModal / close and popover mutations (`dialog`),
  the CloseWatcher bindings (`close_watcher`, over the facade's wrapper
  store lent as `CloseWatcherBindings`) and the FormData constructor's
  failure mapping (`form_data`; FormData itself is bound in the fetch
  area). Its
  Page callbacks are the `doors`: `FocusChangeHandler` (focus / blur),
  `FormValidationHandler` (checkValidity / reportValidity),
  `SubmitFormHandler` (submit / requestSubmit), `FormDataConstructor`
  (FormData(form, submitter)) and `CloseWatcherHost` (the document's
  CloseWatcher stack); `webapi::dom_bindings` re-exports them. It depends
  on `webapi_bindings`, `javascript`, `dom`, `interaction` (core/html
  forms, validation, CloseWatcher and fileapi values) and `foundation`.
  The facade keeps the host-call dispatch, the `PrepareInvocation`
  continuations that call the doors, the `__formElements` collection, the
  wrapper store with FormData / FormDataEvent construction,
  ElementInternals, the DOMException mapping of dialog /
  popover failures and the InputEvent DataTransfer projection (Blink
  core/clipboard, not core/html). Wave B1 (routed): `idl/` holds Chromium's html_input_element, html_option_element,
  html_select_element, html_dialog_element, html_details_element and
  html_image_element `.idl` files (each header names its webidl_codegen
  adaptations); `bindings::HTMLElementBinding` implements their generated
  traits (`input_element`, `option_element`, `select_element`,
  `dialog_element`, `details_element`, `image_element`) and
  `bindings::Dispatch` returns an `HTMLOperation` (a result, a
  `DOMMutation` to emit, a deferred validity call or a checkValidity /
  reportValidity door continuation), `None` for members still on the
  hand-written path. HTMLSelectElement.selectedIndex's setter is the DOM
  owner's `kSelectOption` mutation (SelectOption with the deselect-others
  and make-dirty flags). build.rs binds the implemented members
  (`GenerateBindings`; select's `options` is a host member answered by the
  facade's collection); the facade runs the `HTMLOperation` after its
  document borrow is released (`RunGenerated`: dialog / popover mutations
  map their DOMException, validity reads run `CallFormValidation`,
  checkValidity / reportValidity stay the `PrepareInvocation` door
  continuation). Group 7a (below) generated HTMLElement and the other
  HTML element interfaces, ValidityState, text-control selection, the form
  submission attributes and Image() / Audio().
- `webapi_css` (wave R2): Blink core/css native implementations, on the
  existing glue. It holds CSSComputedStyleDeclaration's property
  serialization for getComputedStyle (`computed_style`), the inline
  CSSStyleDeclaration (`css_style_declaration`: CssPropertyInfo /
  ParseCSSPropertyID, the V8 named/indexed interceptor resolution,
  getPropertyValue and SetPropertyInternal, which returns the
  InlineStyleChanged `DOMMutation` for the facade to emit),
  CSSStyleSheet / CSSRuleList / document.styleSheets / adoptedStyleSheets
  (`style_sheet`), CSS.supports (`css_namespace`), FontFace (`font_face`)
  and FontFaceSet (`font_face_set`), SelectorQuery for querySelector / querySelectorAll /
  matches / closest (`selector_query`) and the CSS declaration parse of a
  sampled Web Animations effect (`animation_sample`; the Animation /
  KeyframeEffect bindings stay bootstrap script in `webapi_bindings`).
  Its Page callbacks are the doors in `doors` (UpdateStyleForNode and
  ReadUsedMetric, the same callback types as `webapi_dom`'s, plus
  ReadGridTracks, InvalidateStyle, EmitStyleSheet, SampleAnimation and
  ReadFontLoading). `DOMBindingsHost` carries these callbacks. The
  script binding and inspector use the same `ReadGridTracks` callback
  for a whole axis. Page updates layout once for that request and
  returns owned lengths and placement facts. Style resolves the names
  and the computed or used representation. The area depends on `webapi_bindings`,
  `javascript`, `dom`, `cssom`, `style`, `css_parser` and value roots.
  The facade keeps the host-call dispatch, the per-Document
  `SelectorDocumentState` owner and the static NodeList wrapper of
  querySelectorAll, the selector-query snapshot collection kind, the
  CSSStyleDeclaration wrapper creation (`__cssStyleDeclarationCreate`) and
  the CSSOM world value, and the DOM mutation emitter. matchMedia /
  MediaQueryList live in `webapi_window` (`viewport`, `media_query_list`).
  Wave B1 (routed): `idl/` holds Chromium's
  css_style_declaration, css_style_sheet (+ css_style_sheet_init),
  style_sheet, css_rule, css_rule_list and font_face_set .idl files
  (unnamed CSSStyleDeclaration specials and FontFaceSet's setlike
  commented out; its EventHandler attributes are generated; css.idl's
  CSS namespace is bound since group 4). `bindings` maps a `CSSReceiver` (inline or
  computed declaration, sheet, rule list, rule, FontFaceSet, the
  CSSStyleSheet constructor) to the generated dispatch, with the facade's
  `CSSWrappers` for returned CSSOM objects and the doors lent as
  `CSSDoors`. The inline cssText getter/setter are
  AbstractPropertySetCSSStyleDeclaration's (`style::GetInlineCSSText` /
  `SetInlineCSSText`), so the style attribute reads back as
  StylePropertySerializer::AsText ("height: 5px;"). The facade's
  `dom_bindings/css_wrappers` gives each exposed CSSOM object one wrapper
  id (inline / computed declaration per element, sheet, rule list, rule,
  the Document's FontFaceSet, which is a generic EventTarget bound by
  `__cssFontFaceSetBind`) and implements `CSSWrappers`; CSSRuleList keeps
  the host property path for its indexed getter. A declaration is a
  named-property platform object that becomes its id's wrapper
  (`HostNamedPropertiesBinding::wrapper`), so the generated members and the
  V8CSSStyleDeclaration interceptor share it; the computed declaration's
  named setter throws NoModificationAllowedError. element.style's setter is
  [PutForwards=cssText]. CSSStyleSheet.replace, FontFaceSet ready /
  check / load and document.styleSheets are routed in group 9; StyleSheet
  href / media / disabled are not exposed; the computed declaration
  enumerates as empty (length 0).

### What the facade still holds

After phase R the facade (`crates/script/webapi/webapi/src`) is mostly dispatch
glue that phase B's generated bindings replace:

- `WebApiEngine` (`web_api_engine.rs`): the per-window owner Page creates,
  `WebApiMutation` intake and `WebApiEffect` emission.
- `realm_global.rs` (group 12b; formerly `window_bindings.rs`):
  `WindowJavaScriptBindings`, the realm global host over the Window
  area's `WindowGlobalScope`; `window_task_turn.rs`: the Window task turn.
- `dom_bindings.rs` and `dom_bindings/doors.rs`: the host-object
  namespace host (`DOMJavaScriptBindings::get` / `set` / `call` /
  `PrepareInvocation`) that routes each generated member function's typed
  call (group 13a) and each remaining raw host member (`__dom*`,
  `__abort*`, `__navigation*`, `__trustedTypes*`, `__fetchStart`, ...)
  to its area, the DOM mutation emitter,
  `DOMBindingsHost` (which carries the areas' doors from Page) and the
  cross-area wiring (the area ports in `area_ports.rs`: getContext -> WebGL context table, selector queries ->
  static NodeList, FormData construction over the Page's door).
- Wrapper and identity state several areas share: the native wrapper
  store, the host graph (`dom_bindings/host_graph.rs`), collection and Attr
  wrapper ids, the live-collection table and ordinary-descriptor identity
  (`dom_bindings/attributes.rs`).
- Natives not yet in an area after phase R: the AbortSignal /
  DataTransfer / InputDeviceCapabilities objects, custom-element
  definitions and reactions, ElementInternals, execCommand
  (`editor_commands.rs`), the Range wrapper and DOMSelection
  (`range_selection.rs`), text-control selection
  (`text_control_selection.rs`; group 7a moved it to `webapi_html`), Document.hasFocus, activeElement and
  currentScript (phase T below moved the DataTransfer family, custom
  elements and ElementInternals; group 11a below moved execCommand, the
  Range wrapper and DOMSelection to `webapi_dom`).

Since group 7b the generated bindings' Web IDL runtime is
`webapi_bindings/src/idl_runtime.js`. Since group 9c no hand-written API
script is left: `animation_webidl.js` is replaced by `webapi_animation`
(below) and the Window bootstrap source is empty.

## Phase T: the facade keeps routing only

Phases B/B2 had grown the facade back to 16.35k lines (`src`, tests
included) by putting per-API logic and per-API store state next to the
dispatch. Phase T (behaviour-neutral) moved them into the owning areas;
the facade is 13.38k lines (about 11.3k without its unit tests).

The Window's native wrapper store (DOMDataStore + trace graph +
ExecutionContext of one Window) is `dom_bindings/window_store.rs`'s
`WindowWrapperStore` (formerly `abort_signals.rs`' `AbortBindings`). An
area borrows it through a store trait of its own and keeps its per-API
state in a struct the store holds:

- `webapi_bindings::wrapper_store`: `NativeObjectStore` (identities,
  tracing, ExecutionContext facts and the DOMException factory, generic
  over the native type so this runtime layer names no engine) and
  `GeneratedCall` (the generated bootstrap's host-call wire: getter,
  setter, constructor, static member, operation), which the areas'
  `Prepare*Member` routers read.
- `webapi_fetch::window_fetch` (`WindowFetchStore` / `WindowFetch`,
  state `WindowFetchState`): fetch(), the body interfaces' routing (realm
  JSON, random source, base URL), XMLHttpRequest's response, completions
  and pending-activity roots, the MessagePort tasks and roots.
- `webapi_window::window_members` (`WindowAreaStore` / `WindowMembers`,
  state `WindowAreaState`): History installation and dispatch, the
  Performance wrapper, entry edges, observer roots and delivery task,
  localStorage / sessionStorage with the Storage interceptor, matchMedia
  and the MediaQueryList members and change events, and the routers of the
  Storage, IdleDeadline, Performance, History and MediaQueryList members.
- `webapi_webgpu::window_gpu` (`GPUStore` / `WindowGPU`, state
  `WindowGPUState`): navigator.gpu's wrapper and root, the GPU members
  and their router.
- `webapi_events::data_transfer` (`DataTransferStore` /
  `WindowDataTransfer`): the DataTransfer, DataTransferItemList,
  DataTransferItem, FileList, InputDeviceCapabilities and InputEvent view
  wrappers, their trace children, the `__inputDataTransfer*` members and
  DataTransfer.setDragImage.
- `webapi_html`: `custom_element_reactions` (the `__ce*` members),
  `element_internals` (the `__internals*` members) and CloseWatcher's
  generated dispatch and router (`close_watcher`, whose
  `CloseWatcherBindings` gained `Host`).
- `webapi_css`: `wrapper_table` (the CSSOM wrapper ids) and
  `computed_style::ComputedStyleNamedProperty`.
- `webapi_dom`: `geometry::ElementScrollOffset` (Element.scrollTop /
  scrollLeft) and `document::DocumentWrite`.

Cross-area hand-offs (ProgressEvent / MediaQueryListEvent creation for the
fetch and window areas, resource timing from XHR / fetch() into
Performance, File values from the fetch area for DataTransfer and
ElementInternals, FormData construction over the HTML door, the DOM
exception mapping for HTML) are store-trait methods the facade implements,
so no area names another.

What stays in the facade, and why:

- `WebApiEngine`, the `JavaScriptHostBindings` implementations of the
  realm global host (`realm_global.rs`) and of the host-object
  namespace host (`dom_bindings.rs`: `get` / `set` / `call` /
  `PrepareInvocation` and the generated registry), the Window task turn,
  door injection (`dom_bindings/doors.rs`' `DOMBindingsHost`).
- The store and its plumbing every area shares: `window_store.rs` (the
  areas' ports onto the store, the members that cross two areas and the
  Page edges; group 11b below moved the rest out), `host_graph.rs`, the
  listener records
  (`event_listeners.rs`), the collection / iterator / record tables of the
  original host protocol. (The ScriptNativeObject adapters of `webapi_dom`
  objects stayed here until group 11a, below, gave `webapi_dom` its
  `interaction` dependency.)
- Facade-routing pass (behaviour-neutral; the facade `src` went from
  14.90k to 14.13k lines, tests included): `dom_bindings/services.rs` is
  gone. The realm's Event dispatch is `webapi_events::realm_events` over
  the facade's `RealmEventHost` (listener invocation, dispatchEvent for
  bindings, a bound Event's dispatch view and methods); the doors moved to
  `dom_bindings/doors.rs` (door injection only); Document.createEvent,
  document.domain, the animation sample and getClientRects stay host
  members in `dom_bindings.rs`' `CallDOMService`, and the dead
  `__fontStatus`, `__eventAttribute`, `computedStyle` and
  `__domTokenListSandbox` members and the string-keyed `metric` /
  `scrollOffset` members are gone (`attributes.rs` calls the Layout
  doors directly). The Window global's call recognisers (generated
  Window members, Window-owned platform objects, supplement routing,
  Navigator.gpu, Crypto.getRandomValues) are
  `webapi_window::window_calls`. innerText's setter and
  HTMLOptionsCollection's mutators are
  `webapi_html::text_and_options_members`. The scoped mutation and
  [CEReactions] scope of a mutating host call is the facade's
  `dom_bindings/mutation_scope.rs` (cross-cutting plumbing, one focus).
- Port pass (behaviour-neutral; `dom_bindings.rs` 4,326 -> 4,162 lines,
  `window_bindings.rs` 1,869 -> 1,840). Cross-area host members now go
  through generated dispatch into their area's Impl, which reaches the
  other area through a port (store trait) the facade implements in
  `dom_bindings/area_ports.rs`:
  - `webapi_dom::node_binding::NodeBindingHost`: Document.hasFocus (the
    Page's focus door), creation of detached SVG points and rectangles,
    ParentNode.querySelector / querySelectorAll,
    Element.matches / closest (the CSS area's SelectorQuery and the
    static NodeList) and getElementsByTagName / getElementsByClassName /
    Document.getElementsByName (the facade's live collection table).
    Element's pointer capture members record a
    `doors::PointerCaptureOperation`; `bindings::Dispatch` returns it as
    `NodeOperation::PointerCapture` and the facade runs the Page's door
    with the document borrow released.
  - `webapi_canvas::bindings::CanvasRenderingContextFactories`:
    HTMLCanvasElement.getContext's factory registry (the webgl area's
    context table).
  - `webapi_window::doors::WindowDocument`: the Window's typed handle to
    its current Document (`dom_bindings/window_document.rs`; bound by
    WebApiEngine, replaced in InstallDocumentForReuse): the viewport
    scroll offset and write behind scrollX / scrollY / scrollTo / scrollBy
    and document.domain. The `viewportScroll*` and `__documentDomain*`
    string members are gone.
  - `cargo test -p webapi --no-run` compiles again (stale test APIs
    replaced; the flattened-style getComputedStyle test deleted).
- Group 10b pass (behaviour-neutral by intent; written without a local
  build, verified at merge; `dom_bindings.rs` 4,162 -> 3,987 lines,
  `window_bindings.rs` unchanged at 1,840):
  - `NodeBindingHost` gains `LiveCollection`, `ActiveElement`,
    `CurrentScript`, `ClassList`, `Implementation` and `Selection`
    (default bodies for the host without services): Node.childNodes,
    ParentNode.children, the Document's HTMLCollection attributes,
    Document.activeElement / currentScript / implementation /
    getSelection and Element.classList are native.
  - `node_binding::NodeRequest` (`NodeOperation::Deferred`) carries a
    node member whose work needs the document borrow released or the
    facade's mutable host: Document.createRange, createTreeWalker /
    createNodeIterator, write / writeln (`area_ports::RunNodeRequest`),
    Document.createEvent and Element.getClientRects /
    getBoundingClientRect (`area_ports::RunGeneratedCall`).
  - HTMLSelectElement.options is native in webapi_html, deferred as
    `HTMLOperation::LiveCollection { kind }` (the facade's collection
    table).
  - Live collections: `webapi_dom::collection_binding` implements the
    generated NodeList (item, length) and HTMLCollection (length, item,
    namedItem) over the members the facade's collection table computes;
    an index read is the indexed property interceptor, whose operation
    `IDLRegistry::SpecialOperation` finds (the `getter` special). The
    collection objects, their caches and the iterator / record tables
    stay the facade's.
  - [CEReactions]: a generated setter's scope comes from
    `IDLRegistry::CEReactions` (the generated `ce_reactions` flag).
  - Deleted arms: the internal CSSStyleSheet member names,
    `getStyle` / `setStyle` / `hasStyle` (the named style getter calls
    getPropertyValue directly) and dialog / popover's direct-call arm.
- Still hand-written (why the two-file deletion is not done): the
  member-name router itself (`DOMJavaScriptBindings::get` / `set` /
  `call` / `PrepareInvocation`, `WindowJavaScriptBindings::invoke` /
  `PrepareInvocation`). Its remaining arms and what each waits for:
  - In Group 11a's modules (they call `get` / `call` or hold the
    objects): the Range constructor / cloneRange /
    createContextualFragment and the Range, geometry, token list and
    other DOM object fallbacks (`range_selection`, `geometry_wrappers`,
    `token_lists`, `dom_objects`), `NativeAttributeGetter`'s fallback to
    `get` (`attributes`), the dataset and CSSStyleDeclaration
    named-property callbacks (`dataset`, `css_wrappers`; to become
    generated named-property interceptors over
    `IDLRegistry::SpecialOperation`), ElementInternals / ValidityState /
    fullscreen / editor commands / scroll members.
  - In Group 11b's `window_store`: the Storage named-property callbacks
    and the Window store's members (`window_members::Prepare*`).
  - Event handler attributes (`is_event_handler` in `get` / `set`) for
    the Window global (receiver 0) and pre-bootstrap receivers; the
    generated EventHandler attributes already use
    `__eventTargetHandlerGet` / `Set`.
  - Collection iterators and result records (`@@iterator` / `next`) and
    the raw-protocol method references before bootstrap (`is_method`).
  - webidl_codegen: generated installation in place of the bootstrap's
    registration members (`__domWrap`, `__domInstall`, `__domInvoke`),
    which needs the realm runtime (`javascript`) to install generated
    prototypes itself; the scoped-mutation member list of
    `mutation_scope.rs` (which members capture their mutations) is
    still a list.
  - The Window global: `WindowJavaScriptBindings::invoke` /
    `PrepareInvocation` (structuredClone, reportError, navigator /
    screen / crypto / performance, Document URL / cookie / domain /
    location, the fallback to the DOM bindings) and its task turn.

Group 11b (behaviour-neutral) shrank the Window store: `window_store.rs`
and its four submodules went from 2,275 lines to one 436-line file.

- Generic plumbing went to `webapi_bindings::wrapper_store`:
  `WrapperStore<N>` (identities, the class table's interface list
  `CLASSED_INTERFACES`, `EnsureObject` / `StoreAt` / the trace walk,
  foreign binding cells, the namespace and the destroyed flag) over the
  facade's `WrapperHooks` (ScriptNativeObject facts, the listener table,
  the host graph, the FormData / DataTransfer File trace children).
  `NativeObjectStore` now has one required method (`Wrappers`) and
  default operations; `webapi_fetch`'s `NativeWrapperStore` and
  `webapi_html`'s `CloseWatcherBindings` sit on it (a blanket impl and a
  supertrait), and `DataTransferStore` lost its foreign-binding methods.
- Per-area logic and state went to the owning area:
  `webapi_events::window_invocation` (the event invocation, formerly
  `AbortInvocation`; the ScriptState invocation, formerly
  `NavigationInvocation`, and its Promise / microtask callbacks;
  dispatchEventForBindings of a native Event; EventTarget::Create; the
  per-Window `WindowEventContext`: listener table, bound Events, current
  event slot, handler wrapper, realm, current Document's store; it names
  the `navigation_history` value root for SerializedScriptValue);
  `webapi_fetch::abort_context` (the AbortSignal context, registry and its
  root, timeout task roots, the Page timeout door, signals' teardown);
  `webapi_fetch::window_fetch` (`DispatchGenerated` of the fetch area's
  interfaces and the `__fetchStart` / `__navigation*` / `__trustedTypes*`
  host members; `WindowFetchState` now holds the Navigation and Trusted
  Types state); `webapi_fetch::form_data::EntryFileObjects`;
  `webapi_html::form_data::ConstructFormData` and
  `webapi_html::close_watcher::ContextDestroyed`. The execCommand Trusted
  Types tests use an injected editor in
  [the Page fixture](../../browser/browser/src/page/layout_output_tests/interaction_components/trusted_types_exec_command.rs).
- Kept in the facade, each with a one-line reason: every area's port
  impl (the store's own facts); the two-area members (fetch aborts at an
  invocation's end, ProgressEvent / MediaQueryListEvent, resource timing,
  FormData over html's construction door, AbortSignal / CloseWatcher
  event targets, `CurrentHistory` for PopStateEvent.state and
  `window.history`, File values for DataTransfer and ElementInternals,
  execCommand's Trusted Types check, the custom element registry's
  Window-owned root, the cross-area teardown order); the Page edges (the
  timeout, CloseWatcher and FormData doors, Navigation / History
  installation, the navigation invocations and listener dispatch lent to
  Interaction).

### Group 11a: API logic out of the facade

Behaviour-neutral. The facade's per-API modules under
`webapi/src/dom_bindings/` now hold only one-line handoffs (and the store
ports a trait impl on a facade type needs); the logic is in the owning
area, which reaches its upstream engines directly and borrows the facade's
per-realm state as a small lent struct for one call (`webapi_dom::
platform_objects::DOMArea`, `webapi_css::css_wrappers::CSSArea`,
`webapi_html::custom_element_bindings::CustomElementsArea`,
`webapi_html::internals_bindings::InternalsArea`):

- `webapi_dom` (now naming `interaction`, an upstream engine the area rule
  already allows): `script_wrappers` (the Window store's
  ScriptNativeObject adapters NativeDOMObject / NativeGeometry /
  NativeRange / NativeTokenList / DatasetObject; `DOMWrapperStore` and
  `GeometryWrappers` hold for every `NativeObjectStore<Native = dyn
  ScriptNativeObject>`), `platform_objects` (TreeWalker / NodeIterator
  with the script NodeFilter, MutationObserver delivery host and its
  observing root, the observers, XMLSerializer / DOMImplementation,
  NamedNodeMap / Attr, StaticRange, Selection over the FrameSelection
  door, live Ranges, DOMTokenList, DOMStringMap), `geometry_wrappers`
  (DOMRect* wrappers, getClientRects, Element's CSSOM View attributes and
  scroll / scrollTo / scrollBy), `editor_commands` (execCommand /
  queryCommand*; the editor and selection door types moved to
  `webapi_dom::doors` and are re-exported by the facade's `doors.rs`),
  `fullscreen` (requestFullscreen / exitFullscreen: their IDL,
  element_fullscreen.idl / document_fullscreen.idl, is this area's),
  `bindings::LegacyNodeImplements` and `document::CreateElementMutation`.
- `webapi_window::viewport_scroll::CallViewportScroll`: the Window branch
  of CSSOM View scrolling (Element.scroll on the scrolling element hands
  its arguments to it through the facade).
- `webapi_css::css_wrappers`: the declaration interceptors, LinkStyle
  .sheet, styleSheets / adoptedStyleSheets, document.fonts and FontFaceSet
  ready / DidLayout, and the most-derived generated CSS dispatch
  (`CSSWindowStore` is the Window store as the area reaches it).
- `webapi_html`: `custom_element_bindings` (reaction invoker, the backup
  queue's microtask, CustomElementRegistry members, [HTMLConstructor]),
  `internals_bindings` (ElementInternals / CustomStateSet / ValidityState
  routing) and `html_element_text::InnerText` (innerText's getter).
- `webapi_events`: `bindings::DispatchMostDerived`,
  `event_listeners::ResolveListenerOptions`,
  `data_transfer::SetDragImageOn`.
- `webapi_fetch::generated_calls`: reading a generated fetch-area call off
  the bootstrap wire and FormData's constructor arguments.
- `webapi_bindings`: `IDLRegistry::MostDerivedDeclaring` (the declaring
  interface selection the css and events areas share) and
  `native_reference::LocalHostObject`.

Ports kept in the facade, and why: an area never names another, so where
one API needs two areas the facade passes a closure: `new` of a custom
element creates it with the DOM area's createElement
(`CreateElementMutation`), ElementInternals maps DOM exceptions with the
DOM area's names, execCommand checks its value with the fetch area's
Trusted Types, Element.scroll on the scrolling element calls the Window
area's viewport scroll, and the labels collection / static NodeList /
DOMException records are the facade's tables. The trait impls on the
facade's types (the store's `ObserverHost`, `CSSWindowStore`, the
bindings' `ScriptEventHost` / `EventBindingHost` / `EventTargetBindingHost`
/ `RealmEventHost`) stay in the facade by Rust's coherence rule; they
delegate. `attributes.rs` remains the generated attribute wire and the
cross-area brand check (`ImplementsDOMInterface`), which select the area
for a receiver and so cannot live in one area.

### Group 12b: the Window global's router is gone

`webapi/src/window_bindings.rs` (1,840 lines, about 600 of them tests)
is deleted; written without a local build, verified at merge.

- `webapi_window::window_global::WindowGlobalScope` is LocalDOMWindow's
  own state (Location, viewport, DOMTimer, ScriptedAnimationController,
  ScriptedIdleTaskController, the host task source, the typed
  `WindowDocument` handle and the Window store's wrapper sources) and
  answers a host call on the realm global (`Invoke`, `Prepare`): the
  generated `Dispatch<Name>` of the Window-owned objects, the generated
  `DispatchWindow` of the [Global] Window, getSelection and navigator.gpu
  over the store's wrappers, the realm's fixed globals (navigator /
  screen / crypto / performance / location, structuredClone and
  reportError per universal_global_scope.cc) and the Document members the
  Window answers (URL, documentURI, cookie, domain, location) through its
  Location and `WindowDocument`. A call it does not answer is the
  Document's or the Window store's (`IsWindowSupplementCall`), whose
  bindings hold the realm's generated registry.
- The facade's realm global host is `webapi::realm_global::
  WindowJavaScriptBindings` (formerly `webapi::window_bindings`): the
  scope plus the cross-area pieces (the fetch area's loader, the
  Document's and the Window store's bindings), each host trait method a
  delegation. The Window task turn is `webapi/src/window_task_turn.rs`.
- Window event handler attributes: Blink's GlobalEventHandlers and
  WindowEventHandlers IDL is in `webapi_window/idl`, merged into Window,
  so the generator's EventHandler rule installs every handler on the
  realm global as the attribute event listener (window.onmessage,
  onpopstate, onhashchange, ... are now real attribute listeners, as in
  Blink). Before the bootstrap replaces them, the realm's fixed `on*`
  globals map to the same `__eventTargetHandlerGet` / `Set` members
  (`window_global::WindowEventHandlerAccess`).
- Tests: the timer test is `webapi_window/tests/window_timers.rs`; the
  realm tests are `webapi/tests/window_global.rs` (the composed fixture
  lost its stale `__request` / `__cancelRequest` steps).
- Left: the forward to the DOM bindings (the realm runtime still
  installs generated members through the bootstrap's `__dom*` wire, group
  12a), the Document URL / cookie / domain interception (Document wrapper
  stays a proxy) and the raw fixed globals (`GlobalNames`), which the
  runtime installs before any bootstrap.

### Group 12a: the DOM router out of `dom_bindings.rs`

Behaviour-neutral by intent (written without a local build, verified at
merge). `dom_bindings.rs` went from 3,977 lines to 406: the module list,
the `DOMJavaScriptBindings` type and its `JavaScriptHostBindings` impl,
whose `PrepareInvocation` / `Invoke` / `InvokeWithRuntime` /
`UsesOrdinaryProperties` delegate to the router and whose `PrototypeFor`
reads the wrapper's interface from its owning table. The `dom_bindings/`
tree went from about 7,730 to 7,440 lines.

- Generated installation: the realm runtime defines `__idlInstall` /
  `__idlRegister` (native realm functions calling the global host's new
  `JavaScriptHostBindings::InstallInterfacePrototype` /
  `RegisterBindingFunction`; Blink's V8PerContextData keeps the same
  per-context objects). `idl_runtime.js`'s `install` / `wrap` use them;
  `__domInstall` / `__domWrap`, their router arms and global names are
  gone. The Window (and script_runner's test host) forward the two
  methods to the DOM bindings. `__domInvoke` stays the generated members'
  one host-call entry.
- Named property interceptors from IDL specials:
  `webapi_bindings::named_properties::NamedPropertiesBinding` builds a
  wrapper's handler from its interface's registry entry (setter / deleter
  callbacks when the IDL declares the named setter / deleter special);
  every callback crosses as `__idlNamedGetter` / `Setter` / `Query` /
  `Deleter` / `Enumerator` and is answered by the holder's area through
  the typed `NamedPropertyCallback` (DOMStringMap: webapi_dom, Storage:
  webapi_window, CSSStyleDeclaration: webapi_css). webidl_codegen now
  registers unnamed specials (under their [ImplementedAs] or Blink's
  `Anonymous{Indexed,Named}{Getter,Setter,Deleter}` names, installing no
  member), so dom_string_map.idl and css_style_declaration.idl carry their
  specials (the CSS deleter stays commented out).
- The Range constructor, cloneRange and createContextualFragment are the
  DOM area's (`DOMArea::ConstructDOMObject` /
  `DOMArea::DispatchGeneratedRange`).
- Wrapper interface names are the areas' tables
  (`webapi_dom::bindings::WrapperInterfaceName` over
  `webapi_html::bindings::InterfaceName`, html_tag_names.json5); the
  collection iterator step was `webapi_dom::collections::CollectionIterator::Next`
  (removed in group 13b).
- The rest moved unchanged into focused modules: `host_router.rs` (the
  router still to replace), `embedder.rs` (construction, door binding,
  Window store hand-offs), `generated.rs` (registry, area selection,
  RunGenerated, generated constructors), `collection_table.rs`,
  `dom_exception_records.rs`, `prototypes.rs`; the declaration interceptor
  joined `css_wrappers.rs`, EmitOwnedMutation `mutation_scope.rs`; the
  unit tests (all real-behaviour script tests over the bindings) are
  `dom_bindings/tests.rs`.
- Still hand-written in `host_router.rs` (1,550 lines), each waiting for a
  generated replacement: `get` / `set` / `call` (pre-bootstrap raw
  protocol, records and iterators, event handler attributes of
  pre-bootstrap receivers, the legacy node getters and setters that no
  generated member serves yet, the Range / geometry / token list / DOM
  object fallbacks), `NativeAttributeGetter`'s fallback to `get`
  (`attributes.rs`), the collection `@@iterator` / `next` result records
  (the host's exotic collection wrappers answer the iterator symbol before
  the prototype's %Array.prototype%.values), and `PrepareHostInvocation`'s
  continuation arms (Window store members, fetch / navigation / Trusted
  Types members, DataTransfer, custom elements, frames, focus / click /
  validation / submit doors, the scoped mutation).

### Group 13a: per-member functions replace `__domInvoke`

Behaviour-neutral by intent (written without a local build, verified at
merge). `host_router.rs` (1,550 lines) and the `__domInvoke(receiver,
member, ...)` string entry are deleted.

- Member functions (Blink's generated per-member V8 callbacks, each
  installed with its own function template, idl_member_installer.cc):
  the realm runtime's `__idlMember(interface, index, kind)` asks the
  global host once, at installation (`JavaScriptHostBindings::
  BindingMember`), and creates a native function whose every call is one
  host call carrying the typed member (`HostCall::binding`:
  `HostBindingMember` = the interface's registration entry as an opaque
  `&'static dyn Any`, the member's index in it and a `HostBindingKind`:
  setter, operation, static, constructor, legacy factory function,
  stringifier, iterable step, EventHandler getter / setter) with the
  receiver as its first argument. The receiver selects the wrapper's
  namespace and the member's argument policy (`BindingArgumentPolicy`);
  the forwarded argument policy is gone. javascript names no webapi crate.
- webidl_codegen emits `idlMember(interface, index, IDL_*)` once per
  member (index = `Emitter::MemberIndex`, the member's position in
  `<Name>_INTERFACE.members`) and calls it as `M(this, ...wire)`; the
  constructor is `<Name>$construct`, a [LegacyFactoryFunction] `FM`.
  Each `IDLMemberEntry` stores the name and a reference to shared
  `IDLMemberMetadata`. `DispatchName()` returns the name unless a static
  operation collides with an instance member (e.g. `static json` for
  Response.json). `IDLInterfaceEntry::legacy_factory_function` records
  the factory name. idl_runtime.js has no `invoke`: EventHandler accessors and the
  iterable step are member functions too; the brand check, getter
  creation, fetch()'s load and the [HTMLConstructor] step are the realm's
  own host functions (`__domHasInterface`, `__domCreateGetter`,
  `__fetchStart`, `__htmlConstruct`; `dom_bindings::HOST_FUNCTIONS`).
- `webapi_bindings::binding_member` resolves a typed call
  (`BindingMemberRef`: entry, member entry, kind, dispatch name, the
  host member it stands for, event type, [CEReactions]);
  `GeneratedCall::Read` decodes it, so every area reading generated calls
  (Window global and Window-owned objects, fetch, WebGPU, traversals,
  DataTransfer, custom elements, CloseWatcher, animation, ...) reads the
  typed member. The realm's entries span every bootstrap area
  (`generated::RealmInterface`).
- The facade answers a typed call on the receiver its first argument
  names (`member_calls::CallBindingMember`): a setter through
  `AttributeSetter` with its interface and attribute from the entry, a
  constructor through `IDLConstruct(interface, arguments)`, a static
  member with its interface and dispatch name, an EventHandler accessor
  with the attribute's event type; [CEReactions] of a setter is its own
  entry's (`mutation_scope`). The router's remainder is split by concern:
  `host_properties.rs` (host-intercepted properties of exotic and
  pre-bootstrap receivers), `member_calls.rs` (host calls),
  `invocation.rs` (PrepareInvocation continuations and Invoke).
- Behaviour edges: page script sees the four host functions as global
  names instead of `__domInvoke`; with `BROWSER_PROFILE_DOM_CALLS` a
  generated member call traces once (no outer `__domInvoke` span).
- Left: the native getter (`__domCreateGetter` -> `__domAttributeGetter`
  with the interface and member captured as strings; group 13b reworks
  `NativeAttributeGetter`), the area `Dispatch<Name>` functions and the
  facade's member-keyed arms, which still match the registry's static
  member names (`BindingMemberRef::HostMember`) rather than an index,
  the facade-answered host members of each area's `host` lists, and
  everything `host_router.rs` listed above outside the `__domInvoke` path
  (now in `host_properties.rs` / `invocation.rs`).

### Group 13b: collection iterators and native attribute getters

Behaviour-neutral by intent (written without a local build, verified at
merge).

- Iterable declarations were already generated (webidl_codegen
  `idlIterable` / `idlArrayIterable`, the `<Name>Impl::iterationItem`
  source behind `__idlIterate`; Web IDL 3.7.9, Blink bind_gen
  `make_iterable`): pair iterators (Headers, FormData, URLSearchParams)
  and value iterators without an indexed getter (CustomStateSet and
  FontFaceSet, whose keys are the values themselves) get
  entries / keys / values / forEach / @@iterator and a "<Name> Iterator"
  prototype; a value iterator over an indexed getter (NodeList,
  DOMTokenList) and an interface with only an indexed getter
  (HTMLCollection, DOMRectList, NamedNodeMap) get %Array.prototype%'s.
  The router no longer answers a collection's Symbol.iterator before that
  prototype: its iterator arms, the iterator table and host-graph edge,
  the `{done, value}` result records and
  `webapi_dom::collections::CollectionIterator` are gone;
  %ArrayIteratorPrototype%.next reads the live `length` and indices.
- `NativeAttributeGetter` no longer falls back to the router `get`: after
  the CSS and events areas it calls `GeneratedAttributeGetter` (the live
  collection's generated getters, the node's most derived generated
  interface, then the DOM area's Range / geometry / DOMTokenList /
  platform-object wrappers). DocumentFullscreen's `fullscreenElement` /
  `fullscreenEnabled` / `fullscreen` and HTMLTemplateElement's `content`,
  which only the router's member-name getters answered, are generated
  getters of the DOM and HTML areas. A bound Event's member the generated
  getter declines (a cross-realm UIEvent.view) is still read through
  `webapi_events::realm_events::GetBoundEvent`, the events area's
  projection, until the generated `Window?` type can carry another
  realm's WindowProxy.

## Phase B plan (behaviour -> Blink, per area)

Phase R changed no behaviour. Phase B changes behaviour one area at a time
so a regression is attributable to one area.

- **B0**: a WebIDL code generator (`webidl_codegen`, the analogue of
  Blink's bindings/scripts/bind_gen) reads Chromium's `.idl` files and
  emits per-interface glue on the `webapi_bindings` runtime (argument
  conversion, overload resolution, `[Reflect]`, exceptions, wrapper and
  prototype installation); WebAPI test cases and a baseline are recorded on
  the phase-R binary.
- **B1**: per area, generated bindings over that area's Chromium `.idl`
  files replace the hand-written glue. The generated code calls the area's
  natives directly; that area's part of `dom_webidl.js` and its
  string-keyed dispatch in the facade are deleted, and its natives still in
  the facade move into the area.
- **B2**: delete what remains of `dom_webidl.js` and give `webapi_webgpu`
  its NotSupported surface. The facade keeps `WebApiEngine`, the host-trait
  implementation, door injection and cross-area wiring.
  Status after group 9: B2 is complete; `pending_webidl.js` is deleted
  (group 9 below). Limits: PerformanceTiming reads the time origin for
  every timestamp (no navigation timing is recorded); reaction exceptions
  are reported through the realm's error channel, not the Window's error
  event.
  - `animation_webidl.js` (Animation, KeyframeEffect, document.timeline,
    Element.animate / getAnimations, Document.getAnimations) is gone since
    group 9c (below); nothing hand-written is left.

Group 9 (routed, the last pending script):

- WebGL (`webapi_webgl`): getParameter and readPixels are host members the
  facade prepares with the realm runtime (`bindings::PrepareContextMember`):
  VIEWPORT / SCISSOR_BOX / ALIASED_*_RANGE answer a new Int32Array /
  Float32Array through the runtime's new `CreateTypedArray`
  (webgl_rendering_context_base.cc:8041-8085); readPixels carries the
  [ViewReference] adaptation and fills the caller's view from the engine's
  `ReadPixels` (RGBA / UNSIGNED_BYTE from the default framebuffer,
  5155-5345; the WebGL2 offset overloads are commented out); drawBuffers is
  native over the engine's `DrawBuffers` (webgl2_rendering_context_base.cc:
  3330-3383). The non-standard `__snapshot` is gone (tests use readPixels).
- FontFace (`webapi_css::font_face`, font_face.idl and
  font_face_descriptors.idl): the generated FontFace wraps the Document's
  face owner (`dom::font_loading::FontFace`; one wrapper per face in the
  CSS wrapper table, which keeps the face alive). The constructor, the
  descriptor attributes and status are native; creation (FontFace::Create:
  a string source parsed as `src`, binary data decoded synchronously),
  descriptor parsing and loading go through the Page's `FontFaceHost` door
  (`webapi_css::doors`, implemented over the frame's
  DocumentResourceFetcher in browser `frame_dom_host.rs`). `loaded` and
  load() are host members: the area creates the promise with the realm
  runtime and the DOM owner settles it from its load-status task
  (FontFace::SetLoadStatus), the settlement running as a Window task.
- FontFaceSet (`webapi_css::font_face_set`): the setlike is spelled out
  (size / has / add / delete / clear and a value iterable) over the
  Document's FontFaceSet owner (CSS-connected faces, then the added ones);
  add / delete / clear publish the change to the font engine's
  FontFaceCache through the `FontFaceHost` door (a loaded face joins it at
  once, an unloaded one loads on text demand). check / load resolve the
  font through the `font` shorthand parser (SyntaxError otherwise) and
  select the faces per family as FontFaceCache::Get /
  CSSSegmentedFontFace::Match / CheckFont do; load is a host member whose
  LoadFontPromiseResolver resolves with the matched faces once loaded.
  `ready` is a host member over the Document's `FontFaceSetDocument`
  ReadyProperty, resolved in a Window task when
  `WebApiEngine::FontFaceSetDidLayout` (the Page's post-layout signal,
  local_frame_view.cc:1894-1920) finds the load finished and no font
  loading through `doors::ReadFontLoading`. document.fonts is
  FontFaceSource's host member (`font_face_source.idl` in webapi_dom): one
  generic EventTarget per Document bound to the CSS wrapper key, whose
  prototype is FontFaceSet's. The loading* events are not fired.
- Range.createContextualFragment (range.cc:1001-1054) is a host member: the
  DOM area (`range::CreateContextualFragment`) picks the context element and
  records kCreateFragment plus a kSetInnerHTML whose `source_node_id` names
  it; the fragment parser parses with that context and pops html / head /
  body (fragment_parser.cc:285-331).
- Element.attributes: Chromium's attr.idl and named_node_map.idl are bound
  natively (`webapi_dom::named_node_map`): one NamedNodeMap per element and
  one Attr per attribute in the DOM owner (`persistent_document::attr`).
  The wrapper graph traces both directions while attached. Detached Attrs
  keep their value. The bindings implement setNamedItem(NS) / removeNamedItem(NS) with
  InUseAttributeError / NotFoundError, indexed and named properties through
  the wrapper's property path, and an Attr's Node members (nodeType 2,
  nodeName, nodeValue / textContent, ownerDocument). Other Node members and
  EventTarget are not answered for an Attr.
- CSSOM: CSSStyleSheet.replace is native (css_style_sheet.cc:556-573; the
  facade settles ToResolvedPromise, a DOMException rejects); StyleSheetList
  (style_sheet_list.idl, named getter commented out) is generated for
  DocumentOrShadowRoot.styleSheets ([SameObject], live, indexed through the
  host property path). DocumentOrShadowRoot.adoptedStyleSheets uses a
  Web IDL ObservableArray of CSSStyleSheet. The generator preserves its
  type through weedle2 as a marked sequence. The realm installs a stable
  Array proxy per receiver. Its indexed writes, truncations and sequence
  replacements update the owning TreeScope through the CSS area. Conversion
  checks each interface brand before assignment. A non-constructed sheet
  raises NotAllowedError during adoption (tree_scope.cc:479-500).
- HTMLElement (`webapi_html`): click() is a host member run through the
  Page's `SimulatedClickHandler` door (Interaction's
  `DispatchSimulatedClickFromScript`, html_element.cc:3689-3695); innerText
  is a host member whose getter is the Page's `ReadInnerText` door
  (Interaction's translated ElementInnerTextCollector,
  `interaction_editing::core::editing::element_inner_text`, over Layout's
  `InnerTextLayoutFacts` / `ForEachInnerTextRun`) and whose setter is
  `html_element_text::SetInnerText` (setInnerText / TextToFragment:
  kSetTextContent, or new <br>s and one replaceChildren kInsertNodes). The
  TrustedScript member of innerText's union is dropped (it converts
  through its stringifier). HTMLOptionsCollection's length setter, add,
  remove and indexed setter run `options_collection` over the owner
  select (html_select_element.cc:246-288, 565-650).
- Behaviour changes (Blink-correct): getParameter returns typed arrays from
  a binding, readPixels exists, drawBuffers validates its buffers;
  document.fonts is a branded FontFaceSet with check / load / ready per
  Blink; createContextualFragment parses in the start node's element
  context; attributes is a live NamedNodeMap of Attr objects;
  document.styleSheets is a StyleSheetList; replace rejects for
  non-constructed sheets; click() fires a trusted simulated click (and
  activation behaviour); innerText reads the rendered text.

Group 9c (routed, the hand-written Web Animations script):

- `webapi_animation` (new area, Blink core/animation): `idl/` holds
  Chromium's animation, animation_effect, keyframe_effect,
  animation_timeline, document_timeline and the timing / options
  dictionaries (CSSNumberish trimmed to double, scroll-driven ranges
  commented out). Animation, AnimationEffect, KeyframeEffect,
  AnimationTimeline and DocumentTimeline are native
  (`window_animations::AnimationBinding`) over Window-store objects bound
  to engine ids; `effect_input` translates EffectInput::Convert (array and
  property-indexed forms, over the runtime's iterator / property reads and
  the new `OwnEnumerablePropertyNames`), `timing_input` TimingInput and
  ParseTimingFunction (validated by the translated CSS parser). The facade
  implements `AnimationStore` in `dom_bindings/window_store/animation_port.rs`
  (AnimationPlaybackEvent from the events area, computed values for neutral
  keyframes from the CSS area).
- The timing model is the engine's: `animation::script_animation`
  (animation.cc play-state machine, pending play / pause tasks, the
  finished-state procedure and finish notification, ready / finished
  promise generations, timing_calculations.cc, keyframe interval
  selection, the document timeline clock). Effects sample into the
  Animation cascade bucket (script animations composite after CSS
  animations), never inline style. The Page drives
  `UpdateAnimationTimingForAnimationFrame` before requestAnimationFrame
  callbacks, `UpdatePendingAnimations` after them (ready promises settle in
  a posted Window task) and `PostAnimate`; the facade dispatches the
  queued finish / cancel AnimationPlaybackEvents before the rAF callbacks.
- Element.animate / getAnimations (animatable.idl) and Document.timeline /
  getAnimations (document_animation.idl, DocumentOrShadowRoot) are host
  members of `webapi_dom` routed by `webapi_dom::animatable` to the
  facade's `AnimatableStore`, which hands them to `webapi_animation`.
- Behaviour changes (Blink-correct): animations start pending and commit
  at the next frame; ready / finished are [SameObject]-per-generation
  promises; finish / cancel are trusted AnimationPlaybackEvents;
  getComputedTiming / getTiming / getKeyframes report Blink's values;
  invalid easings, offsets and durations throw TypeError. Limits:
  composite add / accumulate replace, commitStyles throws
  NotSupportedError, pseudo-element targets and scroll timelines are not
  supported, values that do not interpolate numerically flip at 50%.
- CSSAnimation / CSSTransition (`idl/` css_animation, css_transition;
  css/css_animation.cc, css_transition.cc): the CSS engine's animations
  and transitions are Animation objects of the Window store
  (`AnimationClass`), bound to the CSS engine's object id (the effect id,
  stable while the animation persists) through the door's `RunCSS`
  (`animation::CSSAnimationObjects`; the Animation state they need, ready /
  finished promises, finish notification, ignore_css_play_state_ and a
  script cancel, lives on the CSS engine's records,
  `animation::css_animation_objects`). getAnimations flushes styles, then
  lists the relevant CSS transitions, CSS animations (owning elements in
  tree order) and script animations (Animation::CompareAnimations).
  playState / pending flush styles; currentTime, startTime, effect
  (getTiming, getComputedTiming, getKeyframes, target), animationName /
  transitionProperty, ready / finished (finished resolves when the CSS
  animation finishes and rejects with AbortError when script or a style
  change cancels it), finish / cancel events, play / pause / finish /
  cancel are routed to the CSS engine. Gaps: pause commits at once, the
  setters (startTime, currentTime, playbackRate, effect, timeline,
  KeyframeEffect target / keyframes / composite, updateTiming), reverse
  and updatePlaybackRate throw NotSupportedError, CSS keyframe changes and
  a moved animation-name replace the object.

## Rules

Guards are tests in `tools/crate_ladder/tests/ladder.rs`.

- **`webapi_bindings` names no engine.** It depends only on `javascript`
  and value roots; anything needing `dom`, `style`, `layout`, `paint` or
  `interaction` belongs in an area package or the facade (guard:
  `webapi_bindings_names_no_engine`).
- **Areas never call areas.** An area package (`webapi_dom`, `_events`,
  `_html`, `_css`, `_window`, `_fetch`, `_canvas`, `_webgl`, `_webgpu`,
  `_animation`)
  depends on `webapi_bindings`, `javascript` (HostValue / HostResult),
  value roots and its direct upstream engines, never on another area or
  the facade. Shared needs move to `webapi_bindings` or a value root;
  cross-area wiring happens in the facade (guard:
  `webapi_areas_never_name_areas`).
- **Direct upstream access.** An area reads and mutates its upstream engine
  (`dom`, `cssom`, `style`, `interaction`, loader transports, `canvas`,
  `webgl`, `animation`) directly through that engine's public interface, as Blink
  bindings call core objects. No adapter layer mirrors an upstream object
  model. Areas never name a Paint package, `skia` or a Layout internal
  package; Layout is reached through the `layout` facade if at all (today
  only through doors) (guard:
  `webapi_areas_name_no_paint_or_layout_internals`).
- **Doors only for backward edges.** Work that needs Page (navigation,
  animation ticks, UpdateStyleAndLayoutForNode, tasks, focus, scroll)
  leaves as a typed `WebApiEffect` or through the area's `doors.rs`: narrow
  callback types Page implements and the facade carries to the area
  (`DOMBindingsHost`, the XHR transport). No callback reaches back into
  Page state beyond those doors.
- **`javascript` names no `webapi`.** The runtime defines the host traits;
  `webapi` implements them. Dependencies point from WebAPI to
  `javascript`, never back (guard: `javascript_names_no_webapi`).
- **Context engines name no script.** `canvas` and the GPU engines take
  plain typed arguments and name no `webapi*` or `javascript` crate
  (guard: `canvas_and_gpu_name_no_script`).
- **Value roots stay roots.** DOM, Layout, Interaction and the facade may
  depend on value roots (`fileapi`, observers) without depending on the
  facade.
- `tools/crate_ladder` `dependencies_follow_the_ladder` enforces every
  other engine edge.
