#![allow(non_snake_case)]

//! One document's CSS effects, their transitions and cc model plans.
mod engine;
mod image;
pub mod objects;
mod sampling;
mod scroll_timeline;
pub use compositor_planning;
pub use engine::{CSSAnimationContext, CSSAnimationEngine, ICSSAnimationEngine};
pub use image::ImageAnimationSample;
pub use objects::{
    CSSAnimationObjectAccess, CSSAnimationObjectInfo, CSSAnimationObjectKind, CSSAnimationObjects,
};
pub use playback::{CSSAnimationObjectState, CSSAnimationPlayback, CSSPlaybackMut};
pub use transitions;
