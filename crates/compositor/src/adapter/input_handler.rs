//! Old paths of InputHandler values. The values live with the InputHandler
//! class (cc/input/input_handler.rs) and the compositor_input package. C2
//! removes the paths.
use super::{input_services::InputHostTypes, scrollbar::ScrollbarTransform};
use crate::cc::{
    input::scrollbar::ScrollbarOrientation,
    trees::{
        compositor_commit_data::CompositorCommitData, layer_tree_settings::LayerTreeSettings,
    },
};
pub use crate::cc::input::input_handler::{InputHandlerWeak, InputTraceField, InputTraceValue};
pub(crate) use crate::cc::input::input_handler::InputHost;
pub use compositor_input::input_handler_types::{
    InputFeature, ScrollInputType, ScrollTrackingType, ScrollingThread,
};
pub use compositor_input::input_types::{InputLayerId, InputScrollNodeId};

/// C2: ScrollbarHost (compositor_input) moves with the LayerTreeHostImpl facet
/// that implements it (HostImplInputScrollbarHost); ScrollbarController borrows
/// it.
pub type InputScrollbarHost<'a, B> = dyn compositor_input::scrollbar_controller_boundary::ScrollbarHost<
        Transform = <B as InputHandlerTypes>::Transform,
    > + 'a;

/// C0 seam: an associated-type family that only LayerTreeHostImpl's generic
/// `B` (HostImplTypes) still names. InputHandler itself works on the concrete
/// types; delete this together with HostImplTypes.
pub trait InputHandlerTypes:
    InputHostTypes<
    InputHandler = crate::cc::input::input_handler::InputHandler,
    CompositorCommitData = CompositorCommitData,
    ScrollbarOrientation = ScrollbarOrientation,
    ScrollNode = InputScrollNodeId,
    LayerTreeSettings = LayerTreeSettings,
>
{
    type TraceSpan;
    type Transform: ScrollbarTransform;
    type Elasticity;
}
