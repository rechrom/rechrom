// Generate the WebIDL bindings of idl/*.idl (copied from Chromium
// third_party/blink/renderer/core/frame, core/events and modules/plugins at
// the pinned revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) into
// $OUT_DIR/webidl.rs and the bootstrap installation of the bound interfaces
// into $OUT_DIR/webidl.js.
//
// `native` members are implemented by this area (`bindings`) over the
// Window-owned Location, Navigator, Screen and plugin arrays. Members in no
// list are not exposed: Location.ancestorOrigins (no DOMStringList in this
// area and no ancestor-frame origin door), Navigator.hardwareConcurrency (no
// injected processor count), Screen.onchange / isExtended (window
// management).
//
// Window is the realm global (window.idl is [Global]): its bound members
// are installed on the global object, whose prototype chain is Window ->
// WindowProperties -> EventTarget. `bindings::WindowGlobalBinding`
// implements them over the Window's viewport, DOMTimer and
// ScriptedAnimationController; the facade's realm global host routes the
// generated calls (receiver: the global). Unbound Window members stay
// answered by the realm global host or the Window bootstrap. The
// GlobalEventHandlers / WindowEventHandlers mixins (global_event_handlers.idl,
// window_event_handlers.idl) are merged into Window: their EventHandler
// attributes are generated as the Window's attribute event listener
// accessors (`window_global::WindowEventHandlerAccess` answers the realm's
// fixed `on*` globals before the bootstrap replaces them).
// History (history.idl) is bound in full (`history::HistoryBinding` over
// interaction's History, whose NavigationApiEnvironment the Page implements). Its
// receiver is the Window's History wrapper in the native wrapper store, not
// a Window-owned object id, so the facade selects it by the wrapper's
// native owner (`bindings::DispatchHistory`). Not routed yet: the bootstrap
// History class (window_webidl.js) still replaces the generated one.
use webidl_codegen::Binding;

fn main() {
    webidl_codegen::GenerateBindings(&[
        Binding {
            interface: "WindowProperties",
            native: &[],
            host: &[],
        },
        Binding {
            interface: "Window",
            native: &[
                "innerWidth", "innerHeight", "outerWidth", "outerHeight", "devicePixelRatio",
                "scrollX", "scrollY", "pageXOffset", "pageYOffset", "requestAnimationFrame",
                "cancelAnimationFrame", "setTimeout", "setInterval", "clearTimeout",
                "clearInterval", "queueMicrotask", "isSecureContext", "origin",
                // UniversalGlobalScope btoa / atob (`base64`).
                "btoa", "atob",
                // window_idle_tasks.idl (`scripted_idle_task_controller`):
                // the Window's ScriptedIdleTaskController; the facade's
                // Window task turn runs its idle and timeout tasks.
                "requestIdleCallback", "cancelIdleCallback",
                // LocalDOMWindow::scrollTo / scrollBy over the Page's
                // viewport scroll doors (scroll() is
                // [ImplementedAs=scrollTo]).
                "scroll", "scrollTo", "scrollBy",
                // LocalDOMWindow's BarProps and External (Window-owned
                // objects, `bar_prop`).
                "locationbar", "menubar", "personalbar", "scrollbars", "statusbar", "toolbar",
                "external",
            ],
            // fetch() (window_or_worker_global_scope_fetch.idl): the facade
            // runs the fetch area's GlobalFetch over the Window's loader.
            // matchMedia (window.idl): the facade's MediaQueryMatcher in the
            // Window's wrapper store. localStorage / sessionStorage
            // (window_local_storage.idl, window_session_storage.idl): the
            // Window store's areas behind Storage's named-property wrapper.
            // getSelection (window.idl): the document's Selection in the DOM
            // bindings' store.
            // customElements (window.idl): the Window store's
            // CustomElementRegistry (webapi_html).
            // postMessage (window.idl, DOMWindow::postMessage): the facade
            // serializes in the caller's invocation and schedules the
            // MessageEvent on the target Window's posted-message task
            // source (`dom_bindings::window_post_message`) over the Page's
            // frame door for the incumbent and source Windows.
            // indexedDB (window_or_worker_global_scope_indexed_database.idl,
            // GlobalIndexedDB::indexedDB): the Window store's IDBFactory
            // (webapi_indexeddb).
            // closed / length / opener (DOMWindow::closed / length /
            // openerForBindings): the facade reads the Window's frame through
            // the Page's frame door (`dom_bindings::invocation`). length is
            // [Replaceable]; opener's setter is the bootstrap's
            // OrdinaryDefineOwnProperty (idl/window.idl).
            host: &[
                "fetch", "matchMedia", "localStorage", "sessionStorage", "getSelection",
                "getComputedStyle", "history", "navigation", "customElements", "trustedTypes",
                "postMessage", "name", "closed", "length", "opener", "indexedDB",
                // visualViewport (window.idl): the Window store's
                // VisualViewport (`window_supplements`).
                "visualViewport",
                // scheduler (window_or_worker_scheduler.idl,
                // WindowOrWorkerGlobalScopeScheduler::scheduler): the Window
                // store's DOMScheduler (webapi_fetch `scheduler`).
                "scheduler",
                // createImageBitmap (image_bitmap_factories.idl,
                // ImageBitmapFactories): the canvas area's
                // `image_bitmap::CreateImageBitmap` in the Window's store.
                "createImageBitmap",
            ],
        },
        Binding {
            interface: "Location",
            native: &[
                "assign", "replace", "reload", "href", "toString", "origin", "protocol",
                "host", "hostname", "port", "pathname", "search", "hash",
            ],
            host: &[],
        },
        Binding {
            interface: "Navigator",
            native: &[
                "vendorSub", "productSub", "vendor", "cookieEnabled", "appCodeName", "appName",
                "appVersion", "platform", "product", "userAgent", "language", "languages",
                "onLine", "plugins", "mimeTypes", "javaEnabled", "pdfViewerEnabled",
                "maxTouchPoints",
                // NavigatorUA (navigator_ua.idl): the Window-owned
                // NAVIGATOR_UA_DATA object.
                "userAgentData",
                // NavigatorClipboard (navigator_clipboard.idl): the
                // Window-owned CLIPBOARD object.
                "clipboard",
            ],
            // NavigatorGPU (navigator_gpu.idl): the facade answers the
            // Window store's GPU (webapi_webgpu). NavigatorBeacon
            // (navigator_beacon.idl): the facade runs sendBeacon over the
            // Window's loader (webapi_fetch `beacon`).
            // connection / userActivation (navigator_network_information.idl,
            // navigator_user_activation.idl): the Window store's
            // NetworkInformation and UserActivation (`window_supplements`).
            // locks / permissions / storage (navigator_locks.idl,
            // navigator_permissions.idl, navigator_storage.idl): the Window
            // store's LockManager, Permissions and StorageManager
            // (webapi_fetch `locks`, `permissions`, `storage_manager`).
            host: &[
                "gpu", "sendBeacon", "connection", "userActivation", "locks", "permissions",
                "storage",
            ],
        },
        // navigator_ua_data.idl (`navigator_ua`): the Window-owned
        // NAVIGATOR_UA_DATA object over the embedder's UserAgentMetadata.
        // getHighEntropyValues ([CallWith=ScriptState]) runs in the facade's
        // script invocation: its promise resolves in a Window task.
        Binding {
            interface: "NavigatorUAData",
            native: &["brands", "mobile", "platform", "getHighEntropyValues", "toJSON"],
            host: &[],
        },
        // clipboard.idl: the Window-owned CLIPBOARD object (Navigator's
        // Clipboard supplement). read / readText / write / writeText
        // ([CallWith=ScriptState]) are host members the facade runs over the
        // frame's SystemClipboard (`dom_bindings::async_clipboard`,
        // ClipboardPromise); read and write create and read the fetch
        // area's ClipboardItems (webapi_fetch `clipboard_item`).
        Binding {
            interface: "Clipboard",
            native: &[],
            host: &["read", "readText", "write", "writeText"],
        },
        Binding {
            interface: "PluginArray",
            native: &["length", "item", "namedItem", "refresh"],
            host: &[],
        },
        Binding {
            interface: "MimeTypeArray",
            native: &["length", "item", "namedItem"],
            host: &[],
        },
        Binding {
            interface: "History",
            native: &[
                "length", "scrollRestoration", "state", "go", "back", "forward", "pushState",
                "replaceState",
            ],
            host: &[],
        },
        // Routed (`media_query_list`): the lists live in the Window's
        // wrapper store; addListener / removeListener are answered by the
        // facade's EventTarget listener records; onchange (EventHandler)
        // is not bound and stays a window_webidl.js accessor.
        Binding {
            interface: "MediaQueryList",
            native: &["media", "matches"],
            host: &["addListener", "removeListener"],
        },
        // The Window's Crypto (`crypto`, the Window-owned CRYPTO object, the
        // realm global host's same-object `crypto` attribute): randomUUID
        // and getRandomValues ([ViewReference]: the caller's view crosses as
        // itself and is filled in place in the facade's script invocation)
        // are native. subtle is the Window bootstrap's getter (SubtleCrypto,
        // `webapi_bindings::web_crypto`).
        Binding {
            interface: "Crypto",
            native: &["randomUUID", "getRandomValues"],
            host: &[],
        },
        // Routed (`performance`): the Performance family over the Window's
        // PerformanceTimeline, the native object of the Window store's
        // Performance wrapper; entries, observers and entry lists are
        // wrappers of that store. `now` and `timing` are not bound: the
        // Window bootstrap installs the realm global host's native number
        // operation (no host dispatch) as Performance.prototype.now and a
        // `timing` accessor over the Window-owned PERFORMANCE_TIMING object
        // (a global-namespace object a member of the store cannot name).
        Binding {
            interface: "Performance",
            native: &[
                "timeOrigin", "getEntries", "getEntriesByType", "getEntriesByName",
                "clearResourceTimings", "setResourceTimingBufferSize", "mark", "clearMarks",
                "measure", "clearMeasures", "toJSON", "eventCounts",
            ],
            // timing / navigation ([SameObject]): the Window-owned
            // PerformanceTiming and PerformanceNavigation objects (the
            // facade's realm global host answers them).
            host: &["timing", "navigation"],
        },
        // performance_navigation.idl: the Window-owned PERFORMANCE_NAVIGATION
        // object (`bindings::PerformanceNavigationBinding`).
        Binding {
            interface: "PerformanceNavigation",
            native: &["type", "redirectCount", "toJSON"],
            host: &[],
        },
        // performance_timing.idl: the Window-owned PERFORMANCE_TIMING
        // object (`bindings::PerformanceTimingBinding`).
        Binding {
            interface: "PerformanceTiming",
            native: &[
                "navigationStart", "unloadEventStart", "unloadEventEnd", "redirectStart",
                "redirectEnd", "fetchStart", "domainLookupStart", "domainLookupEnd",
                "connectStart", "connectEnd", "secureConnectionStart", "requestStart",
                "responseStart", "responseEnd", "domLoading", "domInteractive",
                "domContentLoadedEventStart", "domContentLoadedEventEnd", "domComplete",
                "loadEventStart", "loadEventEnd", "toJSON",
            ],
            host: &[],
        },
        Binding {
            interface: "PerformanceEntry",
            native: &["name", "entryType", "startTime", "duration", "toJSON"],
            host: &[],
        },
        Binding {
            interface: "PerformanceMark",
            native: &["constructor", "detail"],
            host: &[],
        },
        Binding {
            interface: "PerformanceMeasure",
            native: &["detail"],
            host: &[],
        },
        Binding {
            interface: "PerformanceEventTiming",
            native: &[
                "processingStart", "processingEnd", "cancelable", "target", "interactionId",
                "toJSON",
            ],
            host: &[],
        },
        // performance_resource_timing.idl / performance_navigation_timing.idl:
        // the timeline's resource and navigation entries
        // (`performance::resource_timing`).
        Binding {
            interface: "PerformanceResourceTiming",
            native: &[
                "initiatorType", "nextHopProtocol", "deliveryType", "workerStart",
                "redirectStart", "redirectEnd", "fetchStart", "domainLookupStart",
                "domainLookupEnd", "connectStart", "connectEnd", "secureConnectionStart",
                "requestStart", "responseStart", "responseEnd", "transferSize",
                "encodedBodySize", "decodedBodySize", "serverTiming", "renderBlockingStatus",
                "responseStatus", "contentType", "contentEncoding", "finalResponseHeadersStart",
                "firstInterimResponseStart", "toJSON",
            ],
            host: &[],
        },
        Binding {
            interface: "PerformanceNavigationTiming",
            native: &[
                "unloadEventStart", "unloadEventEnd", "domInteractive",
                "domContentLoadedEventStart", "domContentLoadedEventEnd", "domComplete",
                "loadEventStart", "loadEventEnd", "type", "redirectCount", "criticalCHRestart",
                "toJSON",
            ],
            host: &[],
        },
        Binding {
            interface: "PerformanceObserver",
            native: &["constructor", "observe", "disconnect", "takeRecords", "supportedEntryTypes"],
            host: &[],
        },
        Binding {
            interface: "PerformanceObserverEntryList",
            native: &["getEntries", "getEntriesByType", "getEntriesByName"],
            host: &[],
        },
        // The paint, largest-contentful-paint, layout-shift, longtask,
        // element and visibility-state entries the Page reports to the
        // timeline (`performance::entry`), their attribution objects and
        // the Window's EventCounts (event_counts.idl: its maplike spelled
        // as the members it declares).
        Binding {
            interface: "PerformancePaintTiming",
            native: &["paintTime", "presentationTime", "toJSON"],
            host: &[],
        },
        Binding {
            interface: "LargestContentfulPaint",
            native: &[
                "renderTime", "loadTime", "size", "id", "url", "element", "paintTime",
                "presentationTime", "toJSON",
            ],
            host: &[],
        },
        Binding {
            interface: "LayoutShift",
            native: &["value", "hadRecentInput", "lastInputTime", "sources", "toJSON"],
            host: &[],
        },
        Binding {
            interface: "LayoutShiftAttribution",
            native: &["node", "previousRect", "currentRect", "toJSON"],
            host: &[],
        },
        Binding {
            interface: "PerformanceLongTaskTiming",
            native: &["attribution", "toJSON"],
            host: &[],
        },
        Binding {
            interface: "TaskAttributionTiming",
            native: &["containerType", "containerSrc", "containerId", "containerName", "toJSON"],
            host: &[],
        },
        Binding {
            interface: "PerformanceElementTiming",
            native: &[
                "renderTime", "loadTime", "intersectionRect", "identifier", "naturalWidth",
                "naturalHeight", "id", "element", "url", "paintTime", "presentationTime", "toJSON",
            ],
            host: &[],
        },
        Binding {
            interface: "VisibilityStateEntry",
            native: &[],
            host: &[],
        },
        Binding {
            interface: "EventCounts",
            native: &["iterable", "size", "get", "has"],
            host: &[],
        },
        // `scripted_idle_task_controller`: deadlines are wrappers of the
        // Window's store.
        Binding {
            interface: "IdleDeadline",
            native: &["timeRemaining", "didTimeout"],
            host: &[],
        },
        // Routed (`storage`): the areas live in the Window's wrapper store;
        // the facade installs the named-property interceptor
        // (StorageArea::AnonymousNamedGetter / Setter, NamedPropertyQuery).
        Binding {
            interface: "Storage",
            native: &["length", "key", "getItem", "setItem", "removeItem", "clear"],
            host: &[],
        },
        // bar_prop.idl / external.idl (`bar_prop`): Window-owned objects.
        Binding {
            interface: "BarProp",
            native: &["visible"],
            host: &[],
        },
        Binding {
            interface: "External",
            native: &["AddSearchProvider", "IsSearchProviderInstalled"],
            host: &[],
        },
        // plugin.idl / mime_type.idl: interface objects only (the plugin
        // arrays are empty: no PDF viewer, DOMPluginArray::
        // IsPdfViewerAvailable).
        Binding {
            interface: "Plugin",
            native: &[],
            host: &[],
        },
        Binding {
            interface: "MimeType",
            native: &[],
            host: &[],
        },
        Binding {
            interface: "Screen",
            native: &[
                "availWidth", "availHeight", "width", "height", "colorDepth", "pixelDepth",
                "availLeft", "availTop",
            ],
            // orientation (screen_screen_orientation.idl): the Window store's
            // ScreenOrientation (`window_supplements`).
            host: &["orientation"],
        },
        // The Window's supplements in its wrapper store
        // (`window_supplements`): VisualViewport, ScreenOrientation,
        // NetworkInformation and UserActivation. Their EventHandler
        // attributes are generated.
        Binding {
            interface: "VisualViewport",
            native: &["offsetLeft", "offsetTop", "pageLeft", "pageTop", "width", "height", "scale"],
            host: &[],
        },
        Binding {
            interface: "ScreenOrientation",
            native: &["angle", "type", "lock", "unlock"],
            host: &[],
        },
        Binding {
            interface: "NetworkInformation",
            native: &["effectiveType", "rtt", "downlink", "saveData"],
            host: &[],
        },
        Binding {
            interface: "UserActivation",
            native: &["hasBeenActive", "isActive"],
            host: &[],
        },
    ]);
}
