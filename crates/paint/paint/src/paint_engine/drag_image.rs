//! Special image recording over the resident Layout/PrePaint owners.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/clipboard/data_transfer.cc:108-157; core/page/drag_controller.cc:1142-1173.
//! DOM dragged flags, lifecycle preparation, native stacking/bounds selection,
//! selection bounds and bitmap rasterization remain with their original owners.
use super::{
    EditingPaintState, PaintArtifact, PaintContext, PaintEngine, PaintLifecycleObserver,
    PaintLifecyclePhase, PaintRect,
};
use paint_input_types::layout_input::{Offset, Size};
use paint_artifact::paint_flags::{PaintFlag, PaintFlags};
use paint_artifact::paint_property_tree::PropertyTreeState;
use paint_artifact::PaintRecording;
use std::{cell::RefCell, sync::Arc};

/// An independently recorded PaintRecord and its source raster coordinate
/// basis. This never aliases, edits or crops Page's ordinary drawing artifact.
pub struct DragImageRecording {
    pub artifact: Arc<PaintArtifact>,
    pub layout_size: Size,
    pub paint_offset: Offset,
    pub border_box_properties: PropertyTreeState,
}
impl PaintEngine {
    /// The native geometry owner has already selected EnclosingLayer's nearest
    /// stacking context, mapped the source bounds into its space and applied
    /// source's 8192 dimension cap. PrePaint supplies the same first fragment's
    /// PaintOffset and LocalBorderBoxProperties, which Layout does not own.
    pub fn RecordNodeDragImage(
        &mut self,
        layer_client_id: u64,
        bounding_box: PaintRect,
        editing: EditingPaintState,
        lifecycle: &dyn PaintLifecycleObserver,
    ) -> Option<DragImageRecording> {
        assert_ne!(layer_client_id, 0, "source PaintLayer identity is required");
        self.RecordDragImage(
            layer_client_id,
            bounding_box,
            editing,
            PaintFlag::kOmitCompositingInfo,
            lifecycle,
        )
    }
    /// Caller supplies FrameSelection::AbsoluteUnclippedBounds clipped by the
    /// visual viewport. No selection geometry is reconstructed by Paint.
    pub fn RecordSelectionDragImage(
        &mut self,
        painting_rect: PaintRect,
        editing: EditingPaintState,
        lifecycle: &dyn PaintLifecycleObserver,
    ) -> Option<DragImageRecording> {
        self.RecordDragImage(
            0,
            painting_rect,
            editing,
            PaintFlag::kSelectionDragImageOnly | PaintFlag::kOmitCompositingInfo,
            lifecycle,
        )
    }
    fn RecordDragImage(
        &mut self,
        layer_client_id: u64,
        rect: PaintRect,
        editing: EditingPaintState,
        flags: PaintFlags,
        lifecycle: &dyn PaintLifecycleObserver,
    ) -> Option<DragImageRecording> {
        let foreign_layers = &self.foreign_layers;
        let painters = &self.painters.0;
        let next_property_id = self.pre_paint.next_property_id;
        self.pre_paint.WithSpecialPaint(
            layer_client_id,
            rect,
            layer_client_id != 0,
            |layer, root, walk| {
                let _trace = browser_tracing::span("paint", "Paint.RecordDragImage");
                // LocalFrameView::PaintOutsideOfLifecycle, source.cc:4521-4530;
                // pinned kPaintTimingIngnoreOutOfLifecyclePaints is enabled.
                let _ignore_timing = (layer_client_id == 0).then(|| {
                    let scope = paint_artifact::ignore_paint_timing_scope::IgnorePaintTimingScope::new();
                    paint_artifact::ignore_paint_timing_scope::IgnorePaintTimingScope::IncrementIgnoreDepth();
                    scope
                });
                // The special paint scope hands out the overridden layer and
                // root occurrences' fragment cursors.
                let source = root;
                let layer_cursor = layer;
                let mut output = PaintRecording::new_in(self.allocator.clone());
                output.resources = source.DocumentResources().cloned();
                let mut paint_context = PaintContext::WithEditing(&mut output, editing);
                paint_context.BindForeignLayers(foreign_layers);
                paint_context.BindPainterRegistry(painters);
                // The documentElement's live `StyleRef().Opacity()`, reached
                // through the source's LayoutView.
                paint_context.SetDocumentElementIsInvisible(
                    source
                        .DocumentElementStyle()
                        .is_some_and(|style| style.Opacity() == 0.0),
                );
                paint_context.SetNextPropertyId(next_property_id);
                let context = RefCell::new(paint_context);
                lifecycle.AdvanceTo(PaintLifecyclePhase::InPaint);
                let frames: &dyn paint_walk::paint_layer_painter::LocalFrameRoots = walk;
                paint_walk::paint_layer_painter::PaintLayerPainter::new(
                    layer_cursor,
                    &context,
                    Some(frames),
                )
                .WithFlags(flags)
                .Paint();
                context.borrow_mut().Finish();
                drop(context);
                lifecycle.AdvanceTo(PaintLifecyclePhase::PaintClean);
                crate::paint_commit::FinalizeArtifact(&mut output);
                // The first fragment's FragmentData: its PaintOffset is local to
                // its LocalBorderBoxProperties transform (fragment_data.h:32-38),
                // the space the recorded ops and the replay state share.
                let first_fragment = layer_cursor
                    .PrePaintData::<prepaint::fragment_data::PrePaintFragmentData>();
                // Node-image source adds first-fragment PaintOffset once. Selection
                // image paints LocalFrameView and uses painting_rect's own origin.
                let paint_offset = match first_fragment {
                    // data_transfer.cc:131-134 adds FirstFragment().PaintOffset().
                    Some(data) if layer_client_id != 0 => {
                        let layer_paint_offset = data.PaintOffset();
                        Offset {
                            x: rect.x + layer_paint_offset.left.ToDouble(),
                            y: rect.y + layer_paint_offset.top.ToDouble(),
                        }
                    }
                    _ => Offset {
                        x: rect.x,
                        y: rect.y,
                    },
                };
                // data_transfer.cc:136-137 FirstFragment().LocalBorderBoxProperties():
                // the replay state the browser converts the recording into
                // (PaintChunksToCcLayer::Convert, as PaintRecordBuilder::
                // EndRecording(replay_state) does).
                let border_box_properties = first_fragment
                    .map_or_else(PropertyTreeState::default, |data| {
                        data.LocalBorderBoxProperties()
                    });
                DragImageRecording {
                    artifact: crate::paint_commit::CommitArtifact(output),
                    layout_size: Size {
                        width: rect.width,
                        height: rect.height,
                    },
                    paint_offset,
                    border_box_properties,
                }
            },
        )
    }
}
