//! Bootstrap WebIDL sources (moved from crates/script/webapi/webapi/src/lib.rs).

// The C++ Web API implementation evaluates these JavaScript source strings
// through its runtime. Keep their source text unchanged while the host bindings
// are ported to Rust; no C++ runtime code is linked or called.

// Window IDL and the hand-written worker bootstrap expose the same optional families.
pub const DOM_GEOMETRY_AVAILABLE: bool = match option_env!("RECHROM_WEB_DOM_GEOMETRY") {
    Some(value) => match value.as_bytes() {
        b"0" => false,
        b"1" => true,
        _ => panic!("RECHROM_WEB_DOM_GEOMETRY must be 0 or 1"),
    },
    None => true,
};

pub const CANVAS_2D_AVAILABLE: bool = match option_env!("RECHROM_WEB_CANVAS_2D") {
    Some(value) => match value.as_bytes() {
        b"0" => false,
        b"1" => true,
        _ => panic!("RECHROM_WEB_CANVAS_2D must be 0 or 1"),
    },
    None => true,
};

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
    source.push_str("(function() {\n'use strict';\n");
    source.push_str(IDL_RUNTIME_SOURCE);
    for (_, part) in generated {
        source.push_str(part);
        source.push('\n');
    }
    source.push_str("\nidlCompleteBootstrap();\n})()\n");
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
