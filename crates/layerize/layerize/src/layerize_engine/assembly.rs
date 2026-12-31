//! Selected engines survive reattachment. Each attachment receives fresh
//! resident state. Only the host implementation can create a protected lease
//! over its own allocation.
pub use super::artifact::PaintArtifactCompositorEngine;
pub use super::main_host::MainLayerTreeHostEngine;
pub use super::main_paint::{IMainPaintEngine, MainPaintEngine, MainPaintInit};
pub use crate::cc::layers::layer::{LayerContext, LayerRef};
pub use crate::commit::main_effects::MainHostInit;
pub use crate::commit::runtime::paint::{
    IPictureRecordingEngine, IScrollbarCanvas, IScrollbarRasterEngine, PictureRecordingEngine,
    PictureSource, ScrollbarRasterEngine,
};
use crate::commit::{
    commit_state::CommitState,
    completion_event::CompletionEvent,
    compositor_commit_data::CompositorCommitData,
    input_types::ElementId,
    layerize_error::LayerizeError,
    property_tree_services::{PropertyTreeFeatures, PropertyTreesOwnerId},
    proxy::ProtectedCommitLease,
    view_transition_request::ViewTransitionElementResourceRects,
};
use crate::commit::{
    event_listener_properties::{EventListenerClass, EventListenerProperties},
    geometry::{Rect, Size},
    main_effects::LocalSurfaceId,
};
pub use crate::runtime::main_paint_config::{PaintFeatureValues, SkiaPaintDiagnostics};
pub use crate::runtime::pac_scroll::PacScrollCallbacks;
pub use crate::runtime::paint::{CpuPaintRecord, CpuPaintValueServices, PaintConfigurationError};
pub use crate::runtime::paint::{PaintArtifact, PaintInput};
pub use crate::runtime::paint_services::{MainLayerServices, MainPaintServices};
use compositor_values::surface_id::SurfaceRange;
use std::sync::Arc;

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
        compositor_tree::input_geometry::Point,
        bool,
        f32,
        scroll_animation::TimeDelta,
    ),
    SetHaveScrollEventHandlers(bool),
    SetEventListenerProperties(EventListenerClass, EventListenerProperties),
    QueueImageDecode(i32, crate::commit::paint::DrawImage, bool),
    RequestPresentationTimeForNextFrame(crate::mutation::PresentationCallback),
    RequestSuccessfulPresentationTimeForNextFrame(crate::mutation::SuccessfulPresentationCallback),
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
    fn ShouldScrollOnMainThread(&self, element: ElementId) -> bool;
    fn CreateSurfaceForeignLayer(
        &mut self,
        range: SurfaceRange,
        stretch: bool,
        deadline: Option<u32>,
    ) -> Arc<dyn ::paint::artifact::ForeignLayer>;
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

/// The callback owner outlives the resident compositor. The compositor
/// retains a weak reference, as in Blink's PropertyTreeManager.
pub struct PaintArtifactCompositorInit<'a> {
    pub callbacks: std::sync::Weak<PacScrollCallbacks>,
    pub layer: LayerContext<'a>,
    pub paint: Arc<MainPaintServices>,
}

// Kept: blink::LocalFrameView::PushPaintArtifactToCompositor, local_frame_view.cc:3253-3277.
pub trait IPaintArtifactCompositorEngine {
    fn CreateCompositor(
        &mut self,
        init: PaintArtifactCompositorInit<'_>,
    ) -> Box<dyn IPaintArtifactCompositor>;
}

pub enum PaintArtifactMutation<'a> {
    ScrollbarPaint {
        element: ElementId,
        opacity: f32,
        thumb_width: i32,
        needs_repaint: bool,
    },
    CompositedAnimationProperties(&'a ::paint::artifact::CompositedAnimationPropertyUpdate),
    DirectlySetScrollOffset(ElementId, &'a crate::commit::geometry::PointF),
    DropScrollDeltaNextCommit(ElementId),
}

pub struct PaintArtifactUpdate<'a> {
    pub input: PaintInput,
    pub previous: Option<&'a Arc<PaintArtifact>>,
    pub source_frame: u64,
    pub lcd_text_preference: crate::mutation::LcdTextPreference,
}

// Kept: blink::PaintArtifactCompositor, local_frame_view.cc:3253-3348.
pub trait IPaintArtifactCompositor {
    fn RootLayer(&self) -> Option<&LayerRef>;
    fn Apply(&mut self, mutation: PaintArtifactMutation<'_>, layer: LayerContext<'_>) -> bool;
    fn Update(
        &mut self,
        update: PaintArtifactUpdate<'_>,
        layer: LayerContext<'_>,
    ) -> Result<crate::mutation::LayerizeUpdateResult, LayerizeError>;
    fn Destroy(self: Box<Self>, layer: LayerContext<'_>);
}
