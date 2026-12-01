//! WebAPI CSS area (Blink third_party/blink/renderer/core/css): the native
//! implementations behind CSSStyleDeclaration (element.style and
//! getComputedStyle), CSSStyleSheet / CSSRuleList / document.styleSheets /
//! adoptedStyleSheets, the CSS namespace (CSS.supports), FontFaceSet
//! (document.fonts.status), SelectorQuery (querySelector*, matches,
//! closest) and the CSS declaration parse of a sampled Web Animations
//! effect. The facade (`webapi::dom_bindings::DOMJavaScriptBindings`) keeps
//! the host-call dispatch entry points and calls into this package; the
//! Page callbacks it needs are the typed doors in `doors`. The generated
//! WebIDL bindings of `idl/` (`idl`, via `webidl_codegen`) are implemented
//! over these natives; `bindings` selects the implementation for a
//! receiver.
//!
//! Dependencies: `webapi_bindings`, `javascript`, `dom`, `cssom`, `style`,
//! `css_parser` and value roots only; never `webapi` or another `webapi_*`
//! area (crates/webapi/README.md, `tools/crate_ladder`).
#![allow(non_snake_case)]

pub mod animation_sample;
pub mod bindings;
pub mod computed_style;
pub mod css_namespace;
pub mod css_wrappers;
pub mod css_style_declaration;
pub mod doors;
pub mod font_face_set;
pub mod idl;
pub mod selector_query;
pub mod style_sheet;
pub mod wrapper_table;
