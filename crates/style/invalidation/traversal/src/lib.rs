// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! One pending invalidation batch. The scheduling engine owns the batch and
//! consumes the node flags, even when scheduling left no sets to walk.
#![allow(non_snake_case)]

mod engine;
mod style_invalidator;

pub use engine::{
    IInvalidationTraversalEngine, InvalidationTraversalContext, InvalidationTraversalEngine,
};
