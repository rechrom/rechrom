#![allow(non_snake_case, non_camel_case_types)]
//! Page's external-input routing enum. Every payload is its owner's own
//! type; Page's arm calls that owner's method and merges the returned
//! `foundation::LifecycleInvalidation` (crates/browser/README.md).
use dom::dom_mutation::DOMMutation;

pub use animation::{AnimationCascadeOrigin, AnimationStyleSample, AnimationTick};
pub use document::{ScrollMutation, ViewportMutation};
pub use document_resources::CSSOMMutation;
pub use dom::InteractionStateMutation;

// cpp: page_mutation/page_mutation.h:76-82
#[derive(Clone)]
pub enum PageMutation {
    DOMMutation(DOMMutation),
    InteractionStateMutation(InteractionStateMutation),
    /// `DocumentResourceFetcher::AddParsedStyleSheet`.
    CSSOMMutation(CSSOMMutation),
    /// `DocumentEngine::ResizeViewport`.
    ViewportMutation(ViewportMutation),
    /// `DocumentEngine::SetScrollOffset`.
    ScrollMutation(ScrollMutation),
    /// The `animation` engine's `AnimationMutation::Tick`.
    AnimationTick(AnimationTick),
}
