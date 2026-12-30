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
// Wave B3 (`body_bindings`): Blob / File
// (core/fileapi), URL with url_file_api and URLSearchParams (core/url),
// FormData (core/html/forms; its constructor is a host member) and
// Request / Response with the Body mixin (core/fetch).
//
// core/url_pattern (`url_pattern`): URLPattern (url_pattern.idl,
// url_pattern_init.idl, url_pattern_options.idl; exec returns `any`).
//
// modules/clipboard (`clipboard_item`): ClipboardItem (clipboard_item.idl),
// beside Blob.
//
// fetch() is a host member of the generated Window (webapi_window); the
// facade runs `global_fetch` over the Window's loader.
//
// core/streams (`streams`): ReadableStream (with pipeTo / pipeThrough),
// ReadableStreamDefaultController, ReadableStreamDefaultReader (with the
// ReadableStreamGenericReader mixin), WritableStream with its default writer
// and controller, TransformStream with its default controller,
// CountQueuingStrategy and ByteLengthQueuingStrategy, and the TransformStreams
// of modules/encoding (TextEncoderStream, TextDecoderStream) and
// modules/compression (CompressionStream, DecompressionStream); Response.body
// is a host member over the body's stream.
//
// The Navigation API is routed (`navigation::NavigationBinding`; the
// NavigateEvent constructor, formData and sourceElement are host members;
// deferPageSwap and the EventHandler attributes are not bound and stay
// bootstrap script on the generated prototypes).
//
// XMLHttpRequest is routed (`xml_http_request::XMLHttpRequestBinding`;
// `response` is a host member; the EventHandler attributes stay bootstrap
// script; responseXML and the runtime-disabled setPrivateToken /
// setAttributionReporting are not bound) with its XMLHttpRequestEventTarget
// / XMLHttpRequestUpload interface objects.
use webidl_codegen::Binding;

fn main() {
    // Keep the generated ReadableStream trait and its implementation in sync.
    // Disabling the pipe methods also removes the options and pair conversions.
    println!("cargo:rerun-if-env-changed=RECHROM_WEB_STREAM_PIPES");
    println!("cargo:rustc-check-cfg=cfg(rechrom_stream_pipes)");
    let pipes = match std::env::var("RECHROM_WEB_STREAM_PIPES").as_deref() {
        Ok("0") => false,
        Ok("1") | Err(std::env::VarError::NotPresent) => true,
        _ => panic!("RECHROM_WEB_STREAM_PIPES must be 0 or 1"),
    };
    if pipes {
        println!("cargo:rustc-cfg=rechrom_stream_pipes");
    }
    let core = &[
        Binding {
            interface: "Headers",
            native: &[
                "constructor", "append", "delete", "get", "getSetCookie", "has", "set",
                "iterable",
            ],
            host: &[],
        },
        // Wave B3 (`body_bindings`, routed). Not bound: Blob.textStream / bytes, File.
        // lastModifiedDate, Body.formData / bytes / textStream and the
        // stream body attributes (commented out in the copied idl/ files).
        Binding {
            interface: "Blob",
            native: &["constructor", "size", "type", "slice", "text", "arrayBuffer"],
            // Blob::stream: a ReadableStream over the Blob's bytes
            // (`window_fetch::BlobStream`).
            host: &["stream"],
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
            // Request::body (Body::body): the body's ReadableStream
            // (`window_fetch::BodyStream`).
            host: &["body"],
        },
        Binding {
            interface: "Response",
            native: &[
                "constructor", "error", "redirect", "json", "type", "url", "redirected", "status",
                "ok", "statusText", "headers", "clone", "bodyUsed", "arrayBuffer", "blob", "text",
            ],
            // Body::body (body.cc:377-392): the body's ReadableStream, created
            // with the realm runtime by `window_fetch::ResponseBody`.
            host: &["body"],
        },
        // core/streams (`streams`, routed): ReadableStream with its default
        // and byte readers, controllers and the two queuing strategies.
        // The pipe methods are installed with the writable interfaces.
        Binding {
            interface: "ReadableStream",
            native: &["constructor", "locked", "cancel", "getReader"],
            host: &[],
        },
        Binding {
            interface: "ReadableStreamDefaultController",
            native: &["desiredSize", "close", "enqueue", "error"],
            host: &[],
        },
        Binding {
            interface: "ReadableStreamDefaultReader",
            native: &["constructor", "read", "releaseLock", "closed", "cancel"],
            host: &[],
        },
        // The byte streams (`streams::readable_byte_stream_controller`,
        // `readable_stream_byob_reader`, `readable_stream_byob_request`).
        Binding {
            interface: "ReadableByteStreamController",
            native: &["byobRequest", "desiredSize", "close", "enqueue", "error"],
            host: &[],
        },
        Binding {
            interface: "ReadableStreamBYOBReader",
            native: &["constructor", "read", "releaseLock", "closed", "cancel"],
            host: &[],
        },
        Binding {
            interface: "ReadableStreamBYOBRequest",
            native: &["view", "respond", "respondWithNewView"],
            host: &[],
        },
        Binding {
            interface: "CountQueuingStrategy",
            native: &["constructor", "highWaterMark", "size"],
            host: &[],
        },
        Binding {
            interface: "ByteLengthQueuingStrategy",
            native: &["constructor", "highWaterMark", "size"],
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
                "scroll", "deferPageSwap",
            ],
            host: &["constructor", "formData", "sourceElement"],
        },
        // Wave B2 (routed): NavigationDeferPageSwapController
        // (navigation_defer_page_swap_controller.idl, runtime feature
        // NavigateEventDeferCrossDocumentCommit) and NavigateEvent.
        // deferPageSwap (`navigation::NavigationBinding`); the Event
        // subclasses that retain script values or Navigation API natives
        // (`navigation::NavigationEventBinding`, `DispatchNavigationEvent`).
        Binding {
            interface: "NavigationDeferPageSwapController",
            native: &["addRestoreCallback"],
            host: &[],
        },
        Binding {
            interface: "NavigationCurrentEntryChangeEvent",
            native: &["constructor", "navigationType", "from"],
            host: &[],
        },
        Binding {
            interface: "PopStateEvent",
            native: &["constructor", "state", "hasUAVisualTransition"],
            host: &[],
        },
        Binding {
            interface: "ErrorEvent",
            native: &["constructor", "message", "filename", "lineno", "colno", "error"],
            host: &[],
        },
        // core/events/promise_rejection_event (`navigation::events`, beside
        // ErrorEvent): an Event subclass retaining script values.
        Binding {
            interface: "PromiseRejectionEvent",
            native: &["constructor", "promise", "reason"],
            host: &[],
        },
        // Wave B2 group 4: FormDataEvent (`form_data_event`, beside
        // FormData, whose brand its formData member checks).
        Binding {
            interface: "FormDataEvent",
            native: &["constructor", "formData"],
            host: &[],
        },
        // `encoding` (modules/encoding over encoding_rs), dispatched by
        // the facade's store; encodeInto ([ViewReference]) writes into the
        // caller's view through the realm runtime.
        Binding {
            interface: "TextEncoder",
            native: &["constructor", "encoding", "encode", "encodeInto"],
            host: &[],
        },
        Binding {
            interface: "TextDecoder",
            native: &["constructor", "encoding", "fatal", "ignoreBOM", "decode"],
            host: &[],
        },
        // Routed (`messaging`, core/messaging and core/events/message_event):
        // same-realm MessageChannel / MessagePort over the Window store and
        // MessageEvent over interaction's MessageEvent. onmessage /
        // onmessageerror are generated EventHandler attributes (the facade
        // starts the port when onmessage is set); MessageEvent.
        // userActivation is not bound.
        Binding {
            interface: "MessageChannel",
            native: &["constructor", "port1", "port2"],
            host: &[],
        },
        Binding {
            interface: "MessagePort",
            native: &["postMessage", "start", "close"],
            host: &[],
        },
        Binding {
            interface: "MessageEvent",
            native: &[
                "constructor", "data", "origin", "lastEventId", "source", "ports",
                "initMessageEvent",
            ],
            host: &[],
        },
        // Routed (`file_reader`, core/fileapi): FileReader over the Window
        // store; result and error are host members (retained script
        // values); the EventHandler attributes are generated.
        Binding {
            interface: "FileReader",
            native: &[
                "constructor", "readAsArrayBuffer", "readAsBinaryString", "readAsText",
                "readAsDataURL", "abort", "readyState",
            ],
            host: &["result", "error"],
        },
        // Routed (`broadcast_channel`, modules/broadcastchannel): the
        // Window's BroadcastChannels over the process-wide provider.
        Binding {
            interface: "BroadcastChannel",
            native: &["constructor", "name", "postMessage", "close"],
            host: &[],
        },
        // Routed (`scheduler`, core/scheduler): the Window's DOMScheduler
        // (window.scheduler) over its web scheduling task queues,
        // TaskController / TaskSignal over AbortController / AbortSignal,
        // and TaskPriorityChangeEvent. onprioritychange is generated.
        Binding {
            interface: "Scheduler",
            native: &["postTask", "yield"],
            host: &[],
        },
        Binding {
            interface: "TaskController",
            native: &["constructor", "setPriority"],
            host: &[],
        },
        Binding {
            interface: "TaskSignal",
            native: &["any", "priority"],
            host: &[],
        },
        Binding {
            interface: "TaskPriorityChangeEvent",
            native: &["constructor", "previousPriority"],
            host: &[],
        },
        // Routed (`locks`, modules/locks): navigator.locks over the
        // process-wide lock table (content/browser/locks LockManager).
        Binding {
            interface: "LockManager",
            native: &["request", "query"],
            host: &[],
        },
        Binding {
            interface: "Lock",
            native: &["name", "mode"],
            host: &[],
        },
        // Routed (`permissions`, modules/permissions): navigator.permissions
        // over Rechrom's default permission states; onchange is generated.
        Binding {
            interface: "Permissions",
            native: &["query"],
            host: &[],
        },
        Binding {
            interface: "PermissionStatus",
            native: &["name", "state"],
            host: &[],
        },
        // Routed (`storage_manager`, modules/quota and
        // modules/file_system_access): navigator.storage.
        Binding {
            interface: "StorageManager",
            native: &["persisted", "persist", "estimate", "getDirectory"],
            host: &[],
        },
        // Routed (`websocket`, modules/websockets): WebSocket over the
        // Window's networking task source. Its `close` event is the events
        // area's CloseEvent. The EventHandler attributes are generated.
        Binding {
            interface: "WebSocket",
            native: &[
                "constructor", "url", "readyState", "bufferedAmount", "extensions", "protocol",
                "close", "binaryType", "send",
            ],
            host: &[],
        },
        // Routed (`event_source`, modules/eventsource).
        Binding {
            interface: "EventSource",
            native: &["constructor", "url", "withCredentials", "readyState", "close"],
            host: &[],
        },
        // Routed (`clipboard_item`, modules/clipboard): ClipboardItem, here
        // beside Blob, whose brand its ClipboardItemData union checks and
        // which getType resolves with. Clipboard.read / write are the
        // window area's host members (the facade's `async_clipboard`).
        Binding {
            interface: "ClipboardItem",
            native: &["constructor", "types", "getType", "supports"],
            host: &[],
        },
    ];
    let stream_pipes = &[
        // core/streams (`streams`, routed): WritableStream with its default
        // writer and controller, TransformStream with its default
        // controller.
        Binding {
            interface: "WritableStream",
            native: &["constructor", "locked", "abort", "close", "getWriter"],
            host: &[],
        },
        Binding {
            interface: "WritableStreamDefaultWriter",
            native: &[
                "constructor", "closed", "desiredSize", "ready", "abort", "close", "releaseLock",
                "write",
            ],
            host: &[],
        },
        Binding {
            interface: "WritableStreamDefaultController",
            native: &["signal", "error"],
            host: &[],
        },
        Binding {
            interface: "TransformStream",
            native: &["constructor", "readable", "writable"],
            host: &[],
        },
        Binding {
            interface: "TransformStreamDefaultController",
            native: &["desiredSize", "enqueue", "error", "terminate"],
            host: &[],
        },
        // modules/encoding and modules/compression TransformStreams
        // (`encoding_streams`, `compression_streams`), routed with the
        // streams.
        Binding {
            interface: "TextEncoderStream",
            native: &["constructor", "encoding", "readable", "writable"],
            host: &[],
        },
        Binding {
            interface: "TextDecoderStream",
            native: &["constructor", "encoding", "fatal", "ignoreBOM", "readable", "writable"],
            host: &[],
        },
        Binding {
            interface: "CompressionStream",
            native: &["constructor", "readable", "writable"],
            host: &[],
        },
        Binding {
            interface: "DecompressionStream",
            native: &["constructor", "readable", "writable"],
            host: &[],
        },
    ];
    let pipe_members = &[Binding {
        interface: "ReadableStream",
        native: if pipes { &["pipeThrough", "pipeTo"] } else { &[] },
        host: &[],
    }];
    let url_pattern = &[
        // core/url_pattern (`url_pattern::binding`, routed like TextEncoder):
        // URLPattern with its URLPatternInit / URLPatternOptions
        // dictionaries. generate and compareComponent are experimental at
        // this revision and commented out of the copied idl.
        Binding {
            interface: "URLPattern",
            native: &[
                "constructor", "test", "exec", "protocol", "username", "password", "hostname",
                "port", "pathname", "search", "hash", "hasRegExpGroups",
            ],
            host: &[],
        },
    ];
    let worker = &[
        // Routed (`workers::dedicated_worker`, core/workers): the Worker
        // object of a dedicated worker over the Window store. onmessage and
        // AbstractWorker's onerror are generated EventHandler attributes.
        Binding {
            interface: "Worker",
            native: &["constructor", "terminate", "postMessage"],
            host: &[],
        },
    ];
    webidl_codegen::GenerateBindingsWithPartials(
        core,
        &[("WORKER", worker), ("URL_PATTERN", url_pattern), ("STREAM_PIPES", stream_pipes)],
        &[("STREAM_PIPE_MEMBERS", pipe_members)],
    );
}
