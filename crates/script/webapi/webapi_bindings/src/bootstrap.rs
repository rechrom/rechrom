//! Bootstrap WebIDL sources (moved from crates/script/webapi/webapi/src/lib.rs).

// The C++ Web API implementation evaluates these JavaScript source strings
// through its runtime. Keep their source text unchanged while the host bindings
// are ported to Rust; no C++ runtime code is linked or called.

// Window IDL and the hand-written worker bootstrap expose the same optional families.
pub const DOM_GEOMETRY_AVAILABLE: bool = foundation::WEB_MODULES.api.dom_geometry;

pub const CANVAS_2D_AVAILABLE: bool = foundation::WEB_MODULES.api.canvas_2d;

/// Canvas interfaces installed in a Window and inherited by dedicated workers.
/// The linked upper bound stays visible at each native dispatch site.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CanvasModules {
    pub drawing: bool,
    pub image_data: bool,
    pub image_bitmap: bool,
    pub offscreen: bool,
    pub encoding: bool,
}

impl CanvasModules {
    pub const AVAILABLE: Self = Self {
        drawing: CANVAS_2D_AVAILABLE,
        image_data: foundation::WEB_MODULES.api.image_data,
        image_bitmap: foundation::WEB_MODULES.api.image_bitmap,
        offscreen: foundation::WEB_MODULES.api.offscreen_canvas,
        encoding: foundation::WEB_MODULES.api.canvas_encoding,
    };

    #[inline]
    pub fn any(self) -> bool {
        // Drawing requires ImageData, offscreen canvases require ImageBitmap.
        (Self::AVAILABLE.image_data && self.image_data)
            || (Self::AVAILABLE.image_bitmap && self.image_bitmap)
    }
}

/// The Web IDL runtime the generated bindings call (receiver brand checks,
/// member installers, ECMAScript-to-IDL conversions), at the top of the DOM
/// bootstrap's scope (`ComposeDOMBootstrap`).
pub const IDL_RUNTIME_SOURCE: &str = include_str!("idl_runtime.js");

/// The realm's DOM bootstrap, one strict-mode scope: the Web IDL runtime,
/// each area's generated `BOOTSTRAP_SOURCE` (webidl_codegen, build-script
/// output) in dependency order (events, dom, css, html, window, webgpu,
/// fetch, canvas, webgl), and the runtime's capture of the installed
/// members the host calls (`idlCompleteBootstrap`). `generated` is (area,
/// source).
pub fn ComposeDOMBootstrap(generated: &[(&str, &str)]) -> String {
    let mut source = String::with_capacity(
        IDL_RUNTIME_SOURCE.len()
            + generated.iter().map(|(_, g)| g.len() + 1).sum::<usize>()
            + 128,
    );
    // bind_gen/interface.py:5782-5793 uses v8_context->Global() for
    // [Global]. Capture this realm's global once for all generated callbacks.
    // The globalThis property can be replaced or deleted by author script.
    source.push_str("(function(globalThis) {\n'use strict';\n");
    source.push_str(IDL_RUNTIME_SOURCE);
    for (_, part) in generated {
        source.push_str(part);
        source.push('\n');
    }
    source.push_str("\nidlCompleteBootstrap();\n})(globalThis)\n");
    source
}

/// The realm's Window bootstrap: SubtleCrypto and CryptoKey
/// (`web_crypto::SUBTLE_CRYPTO_SOURCE`) over the realm global host's
/// `__webcrypto` native, which it captures and removes. `crypto.subtle` is
/// [SecureContext] (crypto.idl). Capture the native Window getter before
/// author code can shadow it. Read it at access time so an initial empty
/// document's replacement uses the current document's SecurityContext.
/// CryptoKey's structured-serialization hooks register through the realm's
/// `__structuredCloneHooks`, which the bootstrap then removes.
pub fn WindowBootstrapSource(crypto: bool) -> String {
    if !crypto {
        // The other bootstrap parts still installed their clone hooks.
        return "delete globalThis.__structuredCloneHooks;\n".into();
    }
    format!(
        "(() => {{\n'use strict';\nconst native = globalThis.__webcrypto;\ntry {{ delete globalThis.__webcrypto; }} catch (_) {{}}\nconst isSecureContext = Object.getOwnPropertyDescriptor(globalThis, 'isSecureContext').get.bind(globalThis);\n({source})(globalThis, native, isSecureContext);\ntry {{ delete globalThis.__structuredCloneHooks; }} catch (_) {{}}\n}})();\n",
        source = crate::web_crypto::SUBTLE_CRYPTO_SOURCE,
    )
}
