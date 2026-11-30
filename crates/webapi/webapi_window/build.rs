// Generate the WebIDL bindings of idl/*.idl (copied from Chromium
// third_party/blink/renderer/core/frame, core/events and modules/plugins at
// the pinned revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) into
// $OUT_DIR/webidl.rs and the bootstrap installation of the bound interfaces
// into $OUT_DIR/webidl.js.
//
// `native` members are implemented by this area (`bindings`) over the
// Window-owned Location, Navigator, Screen and plugin arrays. Members in no
// list are not exposed: Location.ancestorOrigins (no DOMStringList) and
// reload() (no FrameLoader reload door), Navigator.hardwareConcurrency (no
// injected processor count), Screen.onchange / isExtended (window
// management).
//
// Window is the realm global (window.idl is [Global]): its bound members
// are installed on the global object, whose prototype chain is Window ->
// WindowProperties -> EventTarget. `bindings::WindowGlobalBinding`
// implements them over the Window's viewport, DOMTimer and
// ScriptedAnimationController; the facade's realm global host routes the
// generated calls (receiver: the global). Unbound Window members stay
// answered by the realm global host or the Window bootstrap.
// History (history.idl) is bound in full (`history::HistoryBinding` over
// interaction's History, whose HistoryEnvironment the Page implements). Its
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
                "clearInterval", "queueMicrotask",
                // Wave B2, prepared (`base64`): window_webidl.js still
                // assigns its own btoa / atob over these.
                "btoa", "atob",
            ],
            // fetch() (window_or_worker_global_scope_fetch.idl): the facade
            // runs the fetch area's GlobalFetch over the Window's loader.
            // matchMedia (window.idl): the facade's MediaQueryMatcher in the
            // Window's wrapper store.
            host: &["fetch", "matchMedia"],
        },
        Binding {
            interface: "Location",
            native: &[
                "assign", "replace", "href", "toString", "origin", "protocol", "host",
                "hostname", "port", "pathname", "search", "hash",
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
            ],
            host: &[],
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
        // Wave B2, prepared (`crypto`): the interface object only gains
        // randomUUID; getRandomValues (in-place view fill) and the
        // Window's `crypto` attribute (window_or_worker_global_scope_
        // crypto.idl, not copied: binding it would install a getter the
        // bootstrap's `globalThis.crypto = ...` cannot assign over) wait
        // for the facade. subtle (SubtleCrypto) is not exposed.
        Binding {
            interface: "Crypto",
            native: &["randomUUID"],
            host: &[],
        },
        Binding {
            interface: "Screen",
            native: &[
                "availWidth", "availHeight", "width", "height", "colorDepth", "pixelDepth",
                "availLeft", "availTop",
            ],
            host: &[],
        },
    ]);
}
