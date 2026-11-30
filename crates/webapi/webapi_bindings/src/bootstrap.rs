//! Bootstrap WebIDL sources (moved from crates/webapi/webapi/src/lib.rs).

// The C++ Web API implementation evaluates these JavaScript source strings
// through its runtime. Keep their source text unchanged while the host bindings
// are ported to Rust; no C++ runtime code is linked or called.

// cpp: webapi/dom_webidl.inc:1-515
/// The hand-written part of the DOM bootstrap. Its `GENERATED_MARKER`
/// receives the areas' generated interface installation
/// (`ComposeDOMBootstrap`).
pub const DOM_WEBIDL_SOURCE: &str = include_str!("dom_webidl.js");
// cpp: webapi/window_webidl.inc:1-616
pub const WINDOW_WEBIDL_SOURCE: &str = include_str!("window_webidl.js");
// cpp: webapi/animation_webidl.inc:1-119
pub const ANIMATION_WEBIDL_SOURCE: &str = include_str!("animation_webidl.js");

/// Where the generated interface installation goes: after the interfaces
/// the generated ones extend (EventTarget), before the script that extends
/// or completes them.
pub const GENERATED_MARKER: &str = "/*@webidl-generated@*/";

/// The realm's DOM bootstrap: the hand-written source with the areas'
/// generated `BOOTSTRAP_SOURCE`s (webidl_codegen, build-script output)
/// spliced in, in dependency order (an area's interfaces may extend an
/// earlier area's).
pub fn ComposeDOMBootstrap(generated: &[&str]) -> String {
    let (head, tail) = DOM_WEBIDL_SOURCE
        .split_once(GENERATED_MARKER)
        .expect("dom_webidl.js carries the generated-interface marker");
    let mut source = String::with_capacity(
        DOM_WEBIDL_SOURCE.len() + generated.iter().map(|g| g.len()).sum::<usize>(),
    );
    source.push_str(head);
    for part in generated {
        source.push_str(part);
        source.push('\n');
    }
    source.push_str(tail);
    source
}

pub fn WindowBootstrapSource() -> String {
    let mut source =
        String::with_capacity(WINDOW_WEBIDL_SOURCE.len() + ANIMATION_WEBIDL_SOURCE.len());
    source.push_str(WINDOW_WEBIDL_SOURCE);
    source.push_str(ANIMATION_WEBIDL_SOURCE);
    source
}
