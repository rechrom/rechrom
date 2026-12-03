//! Old paths of InputHandler values. The values live with the InputHandler
//! class (cc/input/input_handler.rs) and the compositor_input package. C2
//! removes the paths.
pub use crate::cc::input::input_handler::{InputHandlerWeak, InputTraceField, InputTraceValue};
pub(crate) use crate::cc::input::input_handler::InputHost;
pub use compositor_input::input_handler_types::{
    InputFeature, ScrollInputType, ScrollTrackingType, ScrollingThread,
};
pub use compositor_input::input_types::{InputLayerId, InputScrollNodeId};

/// C2: ScrollbarHost (compositor_input) moves with the LayerTreeHostImpl facet
/// that implements it (HostImplInputScrollbarHost); ScrollbarController borrows
/// it.
pub type InputScrollbarHost<'a> = dyn compositor_input::scrollbar_controller_boundary::ScrollbarHost<
        Transform = crate::runtime::owner_types::Transform,
    > + 'a;

