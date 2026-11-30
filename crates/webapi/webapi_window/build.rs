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
// Window itself is the realm global (window.idl is [Global]); the generator
// has no [Global] interface support, so its members (timers,
// requestAnimationFrame, matchMedia, queueMicrotask, the viewport
// attributes) stay answered by the facade's realm global host.
use webidl_codegen::Binding;

fn main() {
    webidl_codegen::GenerateBindings(&[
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
            interface: "Screen",
            native: &[
                "availWidth", "availHeight", "width", "height", "colorDepth", "pixelDepth",
                "availLeft", "availTop",
            ],
            host: &[],
        },
    ]);
}
