// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! The owner StyleCascade's env() substitution reads.
#![allow(non_snake_case)]
use crate::production_css_value::CSSVariableData;
use foundation::AtomicString;
use std::rc::Rc;

/// Kept: environment variables are supplied by the embedding (safe-area
/// insets, viewport segments; AGENTS 1.5). Blink's
/// DocumentStyleEnvironmentVariables is filled from the browser; the document
/// engine wraps the embedder's resolver to record the builder's env() bits.
// cpp: style_environment_variables.cc:233-264; style_cascade.cc:2351-2390.
pub trait EnvironmentVariableResolver {
    fn ViewportSegmentsEnabled(&self) -> bool;
    fn ResolveEnvironmentVariable(
        &self,
        name: &AtomicString,
        indices: &[u32],
    ) -> Option<Rc<CSSVariableData>>;
    fn HasEnvironmentVariableReference(&self) -> bool {
        false
    }
}
