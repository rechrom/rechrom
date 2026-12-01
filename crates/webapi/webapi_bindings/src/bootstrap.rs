//! Bootstrap WebIDL sources (moved from crates/webapi/webapi/src/lib.rs).

// The C++ Web API implementation evaluates these JavaScript source strings
// through its runtime. Keep their source text unchanged while the host bindings
// are ported to Rust; no C++ runtime code is linked or called.

/// The Web IDL runtime the generated bindings call (receiver brand checks,
/// member installers, ECMAScript-to-IDL conversions), at the top of the DOM
/// bootstrap's scope (`ComposeDOMBootstrap`).
pub const IDL_RUNTIME_SOURCE: &str = include_str!("idl_runtime.js");
/// The members B2 group 8 left as script (its header names each and why),
/// after the generated bindings.
pub const PENDING_WEBIDL_SOURCE: &str = include_str!("pending_webidl.js");
// cpp: webapi/animation_webidl.inc:1-119
pub const ANIMATION_WEBIDL_SOURCE: &str = include_str!("animation_webidl.js");

/// The realm's DOM bootstrap, one strict-mode scope: the Web IDL runtime,
/// each area's generated `BOOTSTRAP_SOURCE` (webidl_codegen, build-script
/// output) in dependency order (events, dom, css, html, window, webgpu,
/// fetch, canvas, webgl), the pending script, and the runtime's capture of
/// the installed members the host calls (`idlCompleteBootstrap`).
/// `generated` is (area, source).
pub fn ComposeDOMBootstrap(generated: &[(&str, &str)]) -> String {
    let mut source = String::with_capacity(
        IDL_RUNTIME_SOURCE.len()
            + PENDING_WEBIDL_SOURCE.len()
            + generated.iter().map(|(_, g)| g.len() + 1).sum::<usize>()
            + 128,
    );
    source.push_str("(function() {\n'use strict';\n");
    source.push_str(IDL_RUNTIME_SOURCE);
    for (_, part) in generated {
        source.push_str(part);
        source.push('\n');
    }
    source.push_str(PENDING_WEBIDL_SOURCE);
    source.push_str("\nidlCompleteBootstrap();\n})()\n");
    source
}

/// The realm's Window bootstrap (the Animation / KeyframeEffect script).
pub fn WindowBootstrapSource() -> String {
    ANIMATION_WEBIDL_SOURCE.to_owned()
}
