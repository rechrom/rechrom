//! The main LayerTreeHost attachment, layer update and commit preparation.
//! Only this owner creates a protected lease over its stable tree allocation.
#![allow(non_snake_case)]
use crate::commit::{
    commit_state::CommitState,
    completion_event::CompletionEvent,
    compositor_commit_data::CompositorCommitData,
    input_types::ElementId,
    property_tree_services::{PropertyTreeFeatures, PropertyTreesOwnerId},
    proxy::ProtectedCommitLease,
    view_transition_request::ViewTransitionElementResourceRects,
};
use crate::commit::{
    event_listener_properties::{EventListenerClass, EventListenerProperties},
    geometry::{Rect, Size},
    main_effects::LocalSurfaceId,
};
use commit::{
    cc::layers::layer::{LayerContext, LayerRef},
    main_effects::MainHostInit,
    runtime::paint_services::MainLayerServices,
};
use compositor_values::surface_id::SurfaceRange;
use layerize_commit as commit;
use std::sync::Arc;

mod main_host;
pub use layerize_commit_preparation::{CommitPreparationEngine, ICommitPreparationEngine};
pub use layerize_layer_update::{ILayerUpdateEngine, LayerUpdateEngine};
pub use main_host::MainLayerTreeHostEngine;

/// One widget's cc host. The proxy and paint services are shared with the
/// exact same attachment's mutator, PAC and commit queue.
pub struct MainLayerTreeHostInit {
    pub params: MainHostInit,
    pub paint: Arc<MainLayerServices>,
}

// Kept: cc::LayerTreeHost::CreateThreaded, cc/trees/layer_tree_host.cc:115-128.
pub trait IMainLayerTreeHostEngine {
    fn CreateLayerTreeHost(&mut self, init: MainLayerTreeHostInit) -> Box<dyn IMainLayerTreeHost>;
}

/// Widget inputs only. Animation and PAC requests have their own receivers.
pub enum MainHostMutation {
    SetViewportRectAndScale(Rect, f32, LocalSurfaceId),
    SetVisualDeviceViewportSize(Size),
    SetTopOverscrollColor(Option<compositor_values::color4f::Color4f>),
    SetPageScaleFactorAndLimits(f32, f32, f32),
    StartPageScaleAnimation(
        paint_artifact::source_input_geometry::Point,
        bool,
        f32,
        scroll_animation::TimeDelta,
    ),
    SetHaveScrollEventHandlers(bool),
    SetEventListenerProperties(EventListenerClass, EventListenerProperties),
    QueueImageDecode(i32, crate::commit::paint::DrawImage, bool),
    RequestPresentationTimeForNextFrame(commit::presentation_time_callback::PresentationCallback),
    RequestSuccessfulPresentationTimeForNextFrame(
        commit::presentation_time_callback::SuccessfulPresentationCallback,
    ),
}

/// A host lends a layer context only during a synchronous operation.
/// WillCommit alone transfers a protected lease to the impl sequence.
// Kept: cc::LayerTreeHost, cc/trees/layer_tree_host.cc:424-503,958-978.
pub trait IMainLayerTreeHost {
    fn Apply(&mut self, mutation: MainHostMutation);
    fn Layers(&mut self) -> LayerContext<'_>;
    /// Wait for any protected commit before consulting the main tree.
    fn HasRootLayer(&self) -> bool;
    fn SetRootLayer(&mut self, root: Option<LayerRef>);
    fn HasElement(&self, element: ElementId) -> bool;
    fn ShouldScrollOnMainThread(&self, element: ElementId) -> bool;
    fn CreateSurfaceForeignLayer(
        &mut self,
        range: SurfaceRange,
        stretch: bool,
        deadline: Option<u32>,
    ) -> Arc<dyn paint_artifact::ForeignLayer>;
    fn ApplyCompositorChanges(
        &mut self,
        data: &mut CompositorCommitData,
    ) -> (
        crate::commit::main_effects::CompositorScrollState,
        Option<f32>,
    );
    fn NotifyTransitionRequestsFinished(
        &mut self,
        id: u32,
        rects: &ViewTransitionElementResourceRects,
    );
    fn RecreateUIResources(&mut self);
    fn UpdateLayers(&mut self, features: &dyn PropertyTreeFeatures) -> bool;
    fn WillCommit(
        &mut self,
        has_updates: bool,
        owner: PropertyTreesOwnerId,
        completion: CompletionEvent,
        blocking: bool,
    ) -> Option<(CommitState, ProtectedCommitLease)>;
    fn SourceFrameNumber(&mut self) -> i32;
    fn SetNeedsCommit(&self);
    fn WaitForProtectedSequenceCompletion(&self);
    fn CommitComplete(&self);
    fn WaitForCommitRelease(&self);
}
