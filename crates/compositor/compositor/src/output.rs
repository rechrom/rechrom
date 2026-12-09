//! What every door returns: the move-only `CompositorOutput` (frame,
//! subscription state and the synchronous InputHandlerProxy results of an
//! input call) and the value-only error.

pub use crate::engine::{
    CompositorError, CompositorInputEffect, CompositorOutput, CompositorPaintInputKind,
};
