//! Bootstrap WebIDL sources (moved from crates/webapi/webapi/src/lib.rs).

// The C++ Web API implementation evaluates these JavaScript source strings
// through its runtime. Keep their source text unchanged while the host bindings
// are ported to Rust; no C++ runtime code is linked or called.

// cpp: webapi/dom_webidl.inc:1-515
/// The hand-written part of the DOM bootstrap. Its `GeneratedMarker`s
/// receive the areas' generated interface installation
/// (`ComposeDOMBootstrap`).
pub const DOM_WEBIDL_SOURCE: &str = include_str!("dom_webidl.js");
/// The Web IDL runtime the generated bindings call (receiver brand checks,
/// member installers, ECMAScript-to-IDL conversions), spliced at the DOM
/// bootstrap's `IDL_RUNTIME_MARKER` (`ComposeDOMBootstrap`).
pub const IDL_RUNTIME_SOURCE: &str = include_str!("idl_runtime.js");
/// Where the Web IDL runtime goes: at the top of the DOM bootstrap's scope.
pub const IDL_RUNTIME_MARKER: &str = "/*@idl-runtime@*/";
// cpp: webapi/window_webidl.inc:1-616
pub const WINDOW_WEBIDL_SOURCE: &str = include_str!("window_webidl.js");
// cpp: webapi/animation_webidl.inc:1-119
pub const ANIMATION_WEBIDL_SOURCE: &str = include_str!("animation_webidl.js");

/// Where an area's generated interface installation goes:
/// `/*@webidl-generated:<area>@*/`, after the interfaces the area's
/// generated ones extend and before the script that extends or completes
/// them (events, then dom, then css; html after HTMLElement).
pub fn GeneratedMarker(area: &str) -> String {
    format!("/*@webidl-generated:{area}@*/")
}

/// The realm's DOM bootstrap: the hand-written source with each area's
/// generated `BOOTSTRAP_SOURCE` (webidl_codegen, build-script output)
/// spliced in at that area's marker. `generated` is (area, source).
pub fn ComposeDOMBootstrap(generated: &[(&str, &str)]) -> String {
    let mut source = String::with_capacity(
        DOM_WEBIDL_SOURCE.len() + IDL_RUNTIME_SOURCE.len() + generated.iter().map(|(_, g)| g.len() + 1).sum::<usize>(),
    );
    source.push_str(DOM_WEBIDL_SOURCE);
    let at = source
        .find(IDL_RUNTIME_MARKER)
        .unwrap_or_else(|| panic!("dom_webidl.js carries the {IDL_RUNTIME_MARKER} marker"));
    source.replace_range(at..at + IDL_RUNTIME_MARKER.len(), IDL_RUNTIME_SOURCE);
    for (area, part) in generated {
        let marker = GeneratedMarker(area);
        let at = source
            .find(&marker)
            .unwrap_or_else(|| panic!("dom_webidl.js carries the {marker} marker"));
        let mut part = (*part).to_owned();
        part.push('\n');
        source.replace_range(at..at + marker.len(), &part);
    }
    source
}

pub fn WindowBootstrapSource() -> String {
    let mut source =
        String::with_capacity(WINDOW_WEBIDL_SOURCE.len() + ANIMATION_WEBIDL_SOURCE.len());
    source.push_str(WINDOW_WEBIDL_SOURCE);
    source.push_str(ANIMATION_WEBIDL_SOURCE);
    source
}
