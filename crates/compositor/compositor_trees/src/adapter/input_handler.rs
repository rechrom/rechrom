//! Old paths of InputHandler values. InputHandler and its values live in
//! compositor_input (input_handler.rs, input_handler_types.rs); C2 removes
//! the paths.
pub use compositor_input::compositor_input_interfaces::InputScrollbarHost;
pub use compositor_input::input_handler::{InputHandlerWeak, InputTraceField, InputTraceValue};
pub use compositor_input::input_handler_types::{
    InputFeature, ScrollInputType, ScrollTrackingType, ScrollingThread,
};
pub use compositor_input::input_types::{InputLayerId, InputScrollNodeId};
