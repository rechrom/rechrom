//! Bootstrap WebIDL sources (moved from crates/webapi/webapi/src/lib.rs).

// The C++ Web API implementation evaluates these JavaScript source strings
// through its runtime. Keep their source text unchanged while the host bindings
// are ported to Rust; no C++ runtime code is linked or called.

// cpp: webapi/dom_webidl.inc:1-515
pub const DOM_WEBIDL_SOURCE: &str = include_str!("dom_webidl.js");
// cpp: webapi/window_webidl.inc:1-616
pub const WINDOW_WEBIDL_SOURCE: &str = include_str!("window_webidl.js");
// cpp: webapi/animation_webidl.inc:1-119
pub const ANIMATION_WEBIDL_SOURCE: &str = include_str!("animation_webidl.js");

pub fn DOMBootstrapSource() -> &'static str {
    DOM_WEBIDL_SOURCE
}

pub fn WindowBootstrapSource() -> String {
    let mut source =
        String::with_capacity(WINDOW_WEBIDL_SOURCE.len() + ANIMATION_WEBIDL_SOURCE.len());
    source.push_str(WINDOW_WEBIDL_SOURCE);
    source.push_str(ANIMATION_WEBIDL_SOURCE);
    source
}
