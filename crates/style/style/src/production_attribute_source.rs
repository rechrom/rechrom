//! The attribute reader moved below the resolver (`style_resolve`), where
//! StyleCascade's attr() substitution reads it.
pub use style_resolve::production_attribute_source::*;
