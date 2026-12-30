//! The one input door of `PaintEngine`: every change from outside Paint
//! arrives as a `PaintMutation` through `PaintEngine::Apply`, which runs
//! synchronously, calls only Paint's own setters and returns the
//! `foundation::LifecycleInvalidation` the change produced.

use std::sync::Arc;

pub use crate::paint_engine::{ForeignLayer, ForeignLayerSize, PaintResources};
pub use paint_artifact::PaintVisualViewportState;

/// The target and stable drawing client of a page's LinkHighlightImpl.
#[derive(Clone, Copy)]
pub struct TapHighlight {
    pub node_id: u64,
    pub client_id: u64,
}

/// Every outside input to Paint. Each variant cites the Chromium call it stands for
/// (revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15).
pub enum PaintMutation {
    /// LinkHighlight::SetTapHighlight / RemoveHighlight (core/page/link_highlight.cc).
    SetTapHighlight(Option<TapHighlight>),
    /// LayoutObject::ImageChanged (core/layout/layout_object.cc:4662-4674) ->
    /// LayoutImage::ImageChanged (core/layout/layout_image.cc:139-196). Applied in place
    /// to the current artifact's resources (same logic as today's
    /// artifact ApplyResourceMutation(PaintMutation::ImageChanged)).
    ImageChanged {
        image_id: image_resource::ImageId,
        revision: u64,
        frame: Arc<image_resource::DocumentImageFrame>,
    },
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
    /// LocalFrameView::SetPaintArtifactCompositorNeedsUpdate
    /// (core/frame/local_frame_view.cc:4839-4843) from outside PrePaint:
    /// CaretDisplayItemClient::UpdateStyleAndLayoutIfNeeded when the caret's
    /// painter block or box fragment changed, so its property tree space may
    /// have changed (core/editing/caret_display_item_client.cc:192-200). The
    /// next published artifact asks Layerize for a full update.
    SetPaintArtifactCompositorNeedsUpdate,
    /// FrameCaret::SetVisibleIfActive (core/editing/frame_caret.cc:254-279):
    /// the caret's persistent effect node takes the visible (1) or hidden
    /// (0.001) opacity in place. The caller then asks Layerize for
    /// PaintArtifactCompositor::DirectlyUpdateCompositedOpacityValue on
    /// `PaintQuery::CaretEffectNode` and repaints the caret only when that
    /// is rejected.
    SetCaretVisibleIfActive { visible: bool },    /// PaintLayerScrollableArea::UpdateScrollOffset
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
    /// The same PaintLayerScrollableArea::UpdateScrollOffset for an offset
    /// cc already applied: LayerTreeHost::ApplyCompositorChanges ->
    /// ScrollableArea::SetScrollOffset(kCompositor), which also marks the
    /// paint properties (paint_layer_scrollable_area.cc:447-449). `scrollers`
    /// are the pending updates for areas whose offsets cc moved. The next
    /// `PaintEngine::Update` updates only their ScrollTranslation nodes in
    /// place (PaintPropertyTreeBuilder::UpdateScrollTranslation, then
    /// DirectlyUpdateScrollOffsetTransform, paint_property_tree_builder.cc:
    /// 3769-3828): the scroll invalidates no paint
    /// (InvalidatePaintForScrollOffsetChange is a no-op for composited
    /// scrolling), so no retained-coverage proof and no walk runs. When the
    /// direct update cannot bind an area it falls back to
    /// `ScrollOffsetChanged`'s path.
    CompositorScrollOffsetChanged { scrollers: Vec<layout::values::PendingScrollUpdate> },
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
