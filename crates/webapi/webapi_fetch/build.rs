// Generate the WebIDL bindings of idl/*.idl (copied from Chromium
// third_party/blink/renderer/core/dom and core/trustedtypes at the pinned
// revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) into $OUT_DIR/webidl.rs
// and the bootstrap installation of the bound interfaces into
// $OUT_DIR/webidl.js.
//
// `native` members are implemented by this area (`abort_signal`,
// `trusted_types`). Members in no list are not exposed: AbortSignal.onabort
// (EventHandler) keeps its bootstrap accessor; the Trusted Types
// fromLiteral / createParserOptions (runtime features off) and the
// factory's introspection (getAttributeType, getPropertyType,
// getTypeMapping) have no native yet.
//
// Headers (core/fetch headers.idl) is bound natively (`headers`), with its
// pair iterable and the HeadersInit sequence-or-record union.
//
// Prepared, not routed (wave B3, `body_bindings`): Blob / File
// (core/fileapi), URL with url_file_api and URLSearchParams (core/url),
// FormData (core/html/forms; its constructor is a host member) and
// Request / Response with the Body mixin (core/fetch).
//
// Still hand-written in the Window bootstrap: Request / Response / fetch()
// (their Body mixin and BodyInit read the bootstrap's script Blob, FormData
// and URLSearchParams values, and fetch() resolves a script Response over a
// script Blob of the `__request` transport's bytes), XMLHttpRequest (its
// event target and upload subset), the Navigation API and History.
//
// Prepared, not routed (the window_webidl.js classes still replace the
// generated interface objects, and the facade does not dispatch these
// receivers yet): XMLHttpRequest (`xml_http_request::XMLHttpRequestBinding`;
// `response` is a host member, the EventHandler attributes, responseXML and
// the runtime-disabled setPrivateToken / setAttributionReporting are not
// bound) with its XMLHttpRequestEventTarget / XMLHttpRequestUpload interface
// objects, and the Navigation API (`navigation::NavigationBinding`; the
// NavigateEvent constructor, formData and sourceElement are host members,
// deferPageSwap and the EventHandler attributes are not bound).
use webidl_codegen::Binding;

fn main() {
    webidl_codegen::GenerateBindings(&[
        Binding {
            interface: "Headers",
            native: &[
                "constructor", "append", "delete", "get", "getSetCookie", "has", "set",
                "iterable",
            ],
            host: &[],
        },
        // Wave B3, prepared, not routed (`body_bindings`): the
        // window_webidl.js script classes still replace these interface
        // objects. Not bound: Blob.stream / textStream / bytes, File.
        // lastModifiedDate, Body.formData / bytes / textStream and the
        // stream body attributes (commented out in the copied idl/ files).
        Binding {
            interface: "Blob",
            native: &["constructor", "size", "type", "slice", "text", "arrayBuffer"],
            host: &[],
        },
        Binding {
            interface: "File",
            native: &["constructor", "name", "lastModified", "webkitRelativePath"],
            host: &[],
        },
        Binding {
            interface: "FormData",
            native: &["append", "delete", "get", "getAll", "has", "set", "iterable"],
            host: &["constructor"],
        },
        Binding {
            interface: "URL",
            native: &[
                "constructor", "parse", "canParse", "href", "toString", "origin", "protocol",
                "username", "password", "host", "hostname", "port", "pathname", "search",
                "searchParams", "hash", "toJSON", "createObjectURL", "revokeObjectURL",
            ],
            host: &[],
        },
        Binding {
            interface: "URLSearchParams",
            native: &[
                "constructor", "size", "append", "delete", "get", "getAll", "has", "set", "sort",
                "iterable", "toString",
            ],
            host: &[],
        },
        Binding {
            interface: "Request",
            native: &[
                "constructor", "method", "url", "headers", "destination", "referrer",
                "referrerPolicy", "mode", "credentials", "cache", "redirect", "integrity",
                "keepalive", "signal", "duplex", "isHistoryNavigation", "clone", "bodyUsed",
                "arrayBuffer", "blob", "json", "text",
            ],
            host: &[],
        },
        Binding {
            interface: "Response",
            native: &[
                "constructor", "error", "redirect", "json", "type", "url", "redirected", "status",
                "ok", "statusText", "headers", "clone", "bodyUsed", "arrayBuffer", "blob", "text",
            ],
            host: &[],
        },
        Binding {
            interface: "AbortController",
            native: &["constructor", "signal", "abort"],
            host: &[],
        },
        Binding {
            interface: "AbortSignal",
            native: &["abort", "timeout", "any", "aborted", "reason", "throwIfAborted"],
            host: &[],
        },
        Binding {
            interface: "TrustedHTML",
            native: &["toString", "toJSON"],
            host: &[],
        },
        Binding {
            interface: "TrustedScript",
            native: &["toString", "toJSON"],
            host: &[],
        },
        Binding {
            interface: "TrustedScriptURL",
            native: &["toString", "toJSON"],
            host: &[],
        },
        Binding {
            interface: "TrustedTypePolicy",
            native: &["name", "createHTML", "createScript", "createScriptURL"],
            host: &[],
        },
        Binding {
            interface: "TrustedTypePolicyFactory",
            native: &[
                "createPolicy", "isHTML", "isScript", "isScriptURL", "emptyHTML", "emptyScript",
                "defaultPolicy",
            ],
            host: &[],
        },
        Binding {
            interface: "XMLHttpRequestEventTarget",
            native: &[],
            host: &[],
        },
        Binding {
            interface: "XMLHttpRequest",
            native: &[
                "constructor", "readyState", "open", "setRequestHeader", "timeout",
                "withCredentials", "upload", "send", "abort", "responseURL", "status",
                "statusText", "getResponseHeader", "getAllResponseHeaders", "overrideMimeType",
                "responseType", "responseText",
            ],
            host: &["response"],
        },
        Binding {
            interface: "XMLHttpRequestUpload",
            native: &[],
            host: &[],
        },
        Binding {
            interface: "Navigation",
            native: &[
                "currentEntry", "entries", "updateCurrentEntry", "transition", "activation",
                "canGoBack", "canGoForward", "navigate", "reload", "traverseTo", "back",
                "forward",
            ],
            host: &[],
        },
        Binding {
            interface: "NavigationHistoryEntry",
            native: &["key", "id", "url", "index", "sameDocument", "getState"],
            host: &[],
        },
        Binding {
            interface: "NavigationDestination",
            native: &["key", "id", "url", "index", "sameDocument", "getState"],
            host: &[],
        },
        Binding {
            interface: "NavigationTransition",
            native: &["navigationType", "from", "to", "committed", "finished"],
            host: &[],
        },
        Binding {
            interface: "NavigationActivation",
            native: &["entry", "from", "navigationType"],
            host: &[],
        },
        Binding {
            interface: "NavigationPrecommitController",
            native: &["redirect", "addHandler"],
            host: &[],
        },
        Binding {
            interface: "NavigateEvent",
            native: &[
                "navigationType", "destination", "canIntercept", "userInitiated", "hashChange",
                "signal", "downloadRequest", "info", "hasUAVisualTransition", "intercept",
                "scroll",
            ],
            host: &["constructor", "formData", "sourceElement"],
        },
    ]);
}
