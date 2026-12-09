//! The one input door of `PaintEngine`: every change from outside Paint
//! arrives as a `PaintMutation` through `PaintEngine::Apply`, which runs
//! synchronously, calls only Paint's own setters and returns the
//! `foundation::LifecycleInvalidation` the change produced.

use std::sync::Arc;

pub use crate::paint_engine::{ForeignLayer, ForeignLayerSize, PaintResources};
pub use paint_artifact::PaintVisualViewportState;

/// Every outside input to Paint. Each variant cites the Chromium call it stands for
/// (revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15).
pub enum PaintMutation {
    /// LayoutObject::ImageChanged (core/layout/layout_object.cc:4662-4674) ->
    /// LayoutImage::ImageChanged (core/layout/layout_image.cc:139-196). Applied in place
    /// to the current artifact's resources (same logic as today's
    /// artifact ApplyResourceMutation(PaintMutation::ImageChanged)).
    ImageChanged {
        image_id: image_resource::ImageId,
        revision: u64,
        frame: Arc<image_resource::DocumentImageFrame>,
    },
    /// Rechrom gap: frame paint resources that Blink keeps on LocalFrameView/Document and
    /// reads live (device scale, color scheme, base background...). Page owns one Arc and
    /// passes it when it changes; same logic as today's UpdatePaintResources.
    ///
    /// R11: removed in wave 2. Paint publishes Layout's document resources
    /// (kept current by Layout's typed environment doors) with the base
    /// background facts of `SetBaseBackgroundColor`.
    ResourcesChanged(Arc<PaintResources>),
    /// LocalFrameView::SetBaseBackgroundColor and
    /// UpdateBaseBackgroundColorRecursively (core/frame/local_frame_view.cc),
    /// with Settings::GetShouldClearDocumentBackground: the embedder's base
    /// background color, whether ViewPainter paints it opaque
    /// (ShouldPaintBaseBackgroundColor) and whether it replaces rather than
    /// blends (should_clear_document_background). Paint applies them to the
    /// document resources every recording publishes and, in place, to the
    /// committed artifact.
    SetBaseBackgroundColor {
        color: foundation::PaintColor,
        paints_opaque: bool,
        clear: bool,
    },
    /// PaintPropertyTreeBuilder::ScheduleDeferred{Transform,Opacity}NodeUpdate
    /// (core/paint/paint_property_tree_builder.cc:4803-4820) -> LocalFrameView::AddPending{Transform,Opacity}Update
    /// (core/frame/local_frame_view.cc:5461-5487). Replaces ApplyAnimationMutation(SetTargetedProperties).
    ScheduleDeferredPropertyUpdates { node_ids: Vec<u64> },
    /// LocalFrameView::RemoveAllPendingUpdates (local_frame_view.cc:5527). Replaces ApplyAnimationMutation(Commit).
    CancelDeferredPropertyUpdates,
    /// PaintLayerScrollableArea::UpdateScrollOffset
    /// (core/paint/paint_layer_scrollable_area.cc:427-481) on a ScrollableArea
    /// whose geometry Layout retained: only scroll offsets changed, which
    /// marks the scroll translations for update. The next
    /// `PaintEngine::Update` first applies them directly
    /// (PaintPropertyTreeBuilder::UpdateScrollTranslation and
    /// PaintArtifactCompositor::DirectlyUpdateScrollOffsetTransform,
    /// paint_property_tree_builder.cc:3769-3828) and records nothing when
    /// that succeeds; otherwise it walks and paints. The sender applies it
    /// immediately before that Update, with the retained-geometry proof in
    /// hand (Layout's ScrollLayoutUpdate::RetainedGeometry).
    ScrollOffsetChanged,
    /// VisualViewport setters mark needs_paint_property_update_ (core/frame/visual_viewport.cc:409,436,614,633,654);
    /// PrePaint pulls it (visual_viewport.cc:145). Replaces SetVisualViewportState.
    VisualViewportChanged(paint_artifact::PaintVisualViewportState),
    /// HTMLMediaElement::SetCcLayer (core/html/media/html_media_element.cc:4791-4797); VideoPainter pulls the layer
    /// (core/paint/video_painter.cc:84-90). Replaces SetForeignLayer.
    SetCcLayer {
        node_id: u64,
        layer: Option<Arc<dyn ForeignLayer>>,
    },
    /// EventHandlerRegistry kWheelEventBlocking change read by PrePaint
    /// (core/paint/pre_paint_tree_walk.cc:215-252, 270-280). Replaces SetBlockingWheelEventHandlerTargets.
    BlockingWheelEventHandlersChanged(Arc<[u64]>),
}
