//! The impl input values (`CompositorMutation::Input`): the InputHandlerProxy
//! events the input owner builds from host input or from an input-queue
//! message (`compositor_values::input_to_impl::InputToImpl`), with the cc
//! input values they carry.

pub use compositor_trees::cc::trees::layer_tree_impl::hit_testing;
pub use hit_testing::{
    CompositorHitTestContext, CompositorHitTestingEngine, ICompositorHitTestingEngine, LayerHitTest,
};
pub use crate::engine::{CompositorInput, CompositorScrollGesture, ScrollPhase};
pub use crate::runtime::engine_assembly::input::{
    CompositorInputContext, CompositorInputEngine, CompositorInputInit, CompositorInputResult,
    ICompositorInputEngine,
};
// cc/input/input_handler.h ScrollInputType.
pub use compositor_input::input_handler_types::{ScrollInputType, ScrollPhaseSource};
pub use compositor_input::TouchFlingStep;
// ui/events/types/scroll_types.h ScrollGranularity, cc ElementId and
// cc/input/main_thread_scrolling_reason.h MainThreadHitTestReason(s).
pub use compositor_values::input_types::{
    ElementId, MainThreadHitTestReason, MainThreadHitTestReasons,
};
pub use compositor_values::touch_action::TouchAction;
pub use compositor_values::ScrollGranularity;
