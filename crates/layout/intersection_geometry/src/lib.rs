//! IntersectionObserver geometry over a document's live LayoutObjects.
//!
//! [`LayoutIntersectionEngine`] resolves the relationship and bounds of a
//! target, clips the result to its root and updates the observation's own
//! scroll cache. The caller supplies a scoped tree borrow for each query.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/intersection_observer/intersection_geometry.cc.
#![allow(non_snake_case)]

mod bounds;
mod clip;
mod observer;
mod scroll;

pub use observer::LayoutIntersectionEngine;
