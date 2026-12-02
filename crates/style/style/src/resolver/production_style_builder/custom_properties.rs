// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Facade exports for pure custom-property resolution and document adapters.
pub use style_resolve::custom_properties::*;

// Moved below the resolver: container-query evaluation during rule matching
// (ContainerQueryEvaluator) reads attributes through the same source.
pub use crate::production_attribute_source as attributes;
pub mod environment;
