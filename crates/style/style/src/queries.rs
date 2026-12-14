//! The Style engine's read door (`StyleEngine::Query`) and the values it
//! returns.

pub use crate::document_style_engine::{CustomPropertyMemoryDiagnostics, StyleQuery};
/// getComputedStyle's read over an element's ComputedStyle owner
/// (core/css/css_computed_style_declaration.cc), with the layout-object
/// facts its layout-dependent properties read.
pub use crate::css_computed_style_declaration::{
    CSSComputedStyleDeclaration, ComputedStyleLayoutObject, ComputedStyleValueOptions,
    LayoutObjectFacts,
};
