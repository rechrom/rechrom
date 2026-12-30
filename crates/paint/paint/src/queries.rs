//! Interaction's borrowed read view of Paint: the PaintLayer order, the
//! committed PrePaint data and the PaintLayerClipper that Blink's hit testing
//! and cursor selection read (PaintLayer::HitTestLayer, PaintLayerClipper,
//! core/paint/paint_layer.cc, paint_layer_clipper.cc). `PaintQuery` borrows
//! the engine's live PrePaint state; it copies and caches nothing.

pub use crate::paint_engine::engine_lifecycle::IPaintEngine;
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
pub type PaintQuery<'a> = &'a dyn PaintQueries;

// Kept: embedders implement this query surface for their own resident state.
pub trait PaintQueries {
    /// FrameCaret::effect_ once a caret has been painted: the node
    /// FrameCaret::SetVisibleIfActive hands PaintArtifactCompositor::
    /// DirectlyUpdateCompositedOpacityValue (frame_caret.cc:254-279).
    fn CaretEffectNode(
        &self,
    ) -> Option<std::sync::Arc<paint_artifact::paint_property_tree::EffectPaintPropertyNode>>;

    /// The PaintLayer `source` names, iterated over Layout's own PaintLayer
    /// children and PaintLayerStackingNode lists
    /// (paint_layer_paint_order_iterator.cc:39-79), which Paint shares.
    fn ReverseResidentLayerOrder<'a>(
        &'a self,
        source: PaintFragmentCursor<'a>,
        selection: ResidentLayerSelection,
    ) -> Option<ResidentPaintLayerOrderCursor<'a>>;

    fn ResidentLayerOrder<'a>(
        &'a self,
        source: PaintFragmentCursor<'a>,
        selection: ResidentLayerSelection,
        reverse: bool,
    ) -> Option<ResidentPaintLayerOrderCursor<'a>>;

    fn ResidentOverlayControlsAfter<'a>(
        &'a self,
        source: PaintFragmentCursor<'a>,
        child: PaintFragmentCursor<'_>,
    ) -> Option<ResidentPaintLayerOrderCursor<'a>>;

    /// Borrow committed PrePaint data for this exact resident Layout fragment.
    fn ResidentHitTest<'a>(&'a self, source: PaintFragmentCursor<'a>) -> Option<ResidentPaintHitTest<'a>>;

    fn ResidentLayerHitTest<'a>(
        &'a self,
        source: PaintFragmentCursor<'a>,
    ) -> Option<ResidentPaintHitTest<'a>>;

    fn CalculateResidentLayerClipRects(
        &self,
        source: PaintFragmentCursor<'_>,
        layer: ResidentPaintHitTest<'_>,
        root: ResidentPaintHitTest<'_>,
        fragment: ResidentPaintHitTest<'_>,
        options: ResidentLayerClipOptions,
    ) -> ResidentLayerClipRects;
}
