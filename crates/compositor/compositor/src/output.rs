//! What every door returns: the move-only `CompositorOutput` (frame,
//! subscription state and the synchronous InputHandlerProxy results of an
//! input call) and the value-only error.

pub use compositor_input::input_handler::TouchPanEnd;
pub use crate::engine::{
    IImplCompositorEngine,
    CompositorError, CompositorInputEffect, CompositorOutput, CompositorPaintInputKind,
};
