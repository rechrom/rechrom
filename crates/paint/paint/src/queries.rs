//! Interaction's borrowed read view of Paint: the PaintLayer order, the
//! committed PrePaint data and the PaintLayerClipper that Blink's hit testing
//! and cursor selection read (PaintLayer::HitTestLayer, PaintLayerClipper,
//! core/paint/paint_layer.cc, paint_layer_clipper.cc). `PaintQuery` borrows
//! the engine's live PrePaint state; it copies and caches nothing.

use crate::pre_paint_tree_walk::PrePaintTreeWalk;
use layout::result::PaintFragmentCursor;

pub use prepaint::paint_order::{ClassifyFragmentPaintLayer, PaintLayerClassification};
pub use prepaint::resident_hit_test::{
    ResidentLayerSelection, ResidentPaintHitTest, ResidentPaintLayerOrderCursor,
};
pub use prepaint::resident_layer_clipper::{
    ResidentLayerClipOptions, ResidentLayerClipRect, ResidentLayerClipRects,
};

/// ClipPathClipper's hit test (core/paint/clip_path_clipper.cc), core/paint
/// code that reads Layout fragments and lives in PrePaint.
pub mod clip_path_clipper {
    pub use prepaint::clip_path_clipper::{
        ClipContentKind, ClipPathContent, ClipPathGeometry, ClipPathLocation, ClipPathReference,
        ClipPathResource, HitTest,
    };
}

/// Read-only PaintLayer queries for hit testing and cursor selection, returned
/// by `PaintEngine::Query`. The borrow prevents a paint lifecycle mutation
/// while a query runs.
#[derive(Clone, Copy)]
pub struct PaintQuery<'a> {
    pre_paint: &'a PrePaintTreeWalk,
    caret_effect: &'a paint_painter_base::paint_context::CaretEffectNode,
}

impl<'a> PaintQuery<'a> {
    pub(crate) fn new(
        pre_paint: &'a PrePaintTreeWalk,
        caret_effect: &'a paint_painter_base::paint_context::CaretEffectNode,
    ) -> Self {
        Self {
            pre_paint,
            caret_effect,
        }
    }

    /// FrameCaret::effect_ once a caret has been painted: the node
    /// FrameCaret::SetVisibleIfActive hands PaintArtifactCompositor::
    /// DirectlyUpdateCompositedOpacityValue (frame_caret.cc:254-279).
    pub fn CaretEffectNode(
        &self,
    ) -> Option<std::sync::Arc<paint_artifact::paint_property_tree::EffectPaintPropertyNode>> {
        self.caret_effect.Node()
    }

    /// The PaintLayer `source` names, iterated over Layout's own PaintLayer
    /// children and PaintLayerStackingNode lists
    /// (paint_layer_paint_order_iterator.cc:39-79), which Paint shares.
    pub fn ReverseResidentLayerOrder(
        &self,
        source: PaintFragmentCursor<'a>,
        selection: ResidentLayerSelection,
    ) -> Option<ResidentPaintLayerOrderCursor<'a>> {
        self.ResidentLayerOrder(source, selection, true)
    }

    pub fn ResidentLayerOrder(
        &self,
        source: PaintFragmentCursor<'a>,
        selection: ResidentLayerSelection,
        reverse: bool,
    ) -> Option<ResidentPaintLayerOrderCursor<'a>> {
        // The query names a PaintLayer, which belongs to its LayoutObject:
        // it is resolved by object identity, so an inline-level layer
        // reached through its FragmentItem cursor names its own PaintLayer.
        // Layout keeps the stacking node's lists current before PrePaint
        // (PaintLayer::UpdateDescendantDependentFlags), so no Paint-side
        // list preparation precedes the query.
        self.pre_paint
            .ResidentLayerOrder(source, selection, None, reverse)
    }

    pub fn ResidentOverlayControlsAfter(
        &self,
        source: PaintFragmentCursor<'a>,
        child: PaintFragmentCursor<'_>,
    ) -> Option<ResidentPaintLayerOrderCursor<'a>> {
        // Both cursors name PaintLayers; resolve them by object identity
        // like ResidentLayerOrder.
        let all = ResidentLayerSelection {
            negative_z: true,
            normal_flow: true,
            positive_z: true,
        };
        self.pre_paint
            .ResidentLayerOrder(source, all, Some(child), false)
    }

    /// Borrow committed PrePaint data for this exact resident Layout fragment.
    pub fn ResidentHitTest(
        &self,
        source: PaintFragmentCursor<'_>,
    ) -> Option<ResidentPaintHitTest<'a>> {
        self.pre_paint.ResidentHitTest(source)
    }

    pub fn ResidentLayerHitTest(
        &self,
        source: PaintFragmentCursor<'_>,
    ) -> Option<ResidentPaintHitTest<'a>> {
        self.pre_paint.ResidentLayerHitTest(source)
    }

    pub fn CalculateResidentLayerClipRects(
        &self,
        source: PaintFragmentCursor<'_>,
        layer: ResidentPaintHitTest<'_>,
        root: ResidentPaintHitTest<'_>,
        fragment: ResidentPaintHitTest<'_>,
        options: ResidentLayerClipOptions,
    ) -> ResidentLayerClipRects {
        self.pre_paint
            .CalculateResidentLayerClipRects(source, layer, root, fragment, options)
    }
}
