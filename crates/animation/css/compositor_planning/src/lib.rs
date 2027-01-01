#![allow(non_snake_case)]

//! Blink's model planning for cc. The compositor remains the execution owner.
mod curves;
mod engine;
pub use compositor_animation::compositor_mutation::PropertyAnimationMutation;
pub use curves::{
    CompositorAnimationCandidate, CompositorAnimationKey, CompositorPropertyCurve,
    CompositorTransformCurve,
};
pub use engine::*;
pub use scroll_animation::TimeTicks;
