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
// Still hand-written in the Window bootstrap: Request / Response / fetch()
// (their Body mixin and BodyInit read the bootstrap's script Blob, FormData
// and URLSearchParams values, and fetch() resolves a script Response over a
// script Blob of the `__request` transport's bytes), XMLHttpRequest (its
// event target and upload subset), the Navigation API and History.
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
    ]);
}
