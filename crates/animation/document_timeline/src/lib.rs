#![allow(non_snake_case)]

//! Document animation clock and one-shot service timer.
mod engine;
pub use animation_data::{DocumentTime, IAnimationTimelineEngine};
pub use engine::{AnimationTimelineEngine, NotifyAnimationTaskStart};
