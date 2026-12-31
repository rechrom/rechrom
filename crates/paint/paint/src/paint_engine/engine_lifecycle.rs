//! Local-root painting. The engine owns the retained artifact and
//! lends its hit-test view to interaction for the duration of a read.
use super::drag_image::DragImageRecording;
use super::PaintEngine as NativePaintEngine;
use super::*;

/// Operations exposed by a local root paint engine to its embedder.
// Kept: the embedder can supply a different engine for each Page.
pub trait IPaintEngine: 'static {
    fn Apply(
        &mut self,
        mutation: crate::mutation::PaintMutation,
    ) -> foundation::LifecycleInvalidation;
    fn Update(&mut self, input: PaintUpdateInput<'_, '_>, until: Until) -> PaintUpdateResult;
    fn Query(&self) -> crate::queries::PaintQuery<'_>;
    fn Artifact(&self) -> Option<&Arc<PaintArtifact>>;
    fn ResetForDocument(&mut self);
    fn ScrollCullRectAdmission(
        &self,
        layout: &dyn layout::lifecycle::ILayoutEngine,
        document: &layout::lifecycle::LayoutDocument,
        scrollers: &[layout::values::PendingScrollUpdate],
    ) -> Option<ScrollCullRectAdmission>;
    fn AnimationTargetedNodes(&self) -> &[u64];
    fn CompositedAnimationPropertyBindings(
        &self,
        layout: &layout::result::LayoutPaintOutput<'_>,
        node_ids: &[u64],
    ) -> Vec<prepaint::CompositedAnimationPropertyBinding>;
    fn RecordNodeDragImage(
        &mut self,
        layer_client_id: u64,
        bounding_box: PaintRect,
        editing: EditingPaintState,
        lifecycle: &dyn PaintLifecycleObserver,
    ) -> Option<DragImageRecording>;
    fn RecordSelectionDragImage(
        &mut self,
        painting_rect: PaintRect,
        editing: EditingPaintState,
        lifecycle: &dyn PaintLifecycleObserver,
    ) -> Option<DragImageRecording>;
}

impl IPaintEngine for NativePaintEngine {
    #[inline]
    fn Apply(
        &mut self,
        mutation: crate::mutation::PaintMutation,
    ) -> foundation::LifecycleInvalidation {
        NativePaintEngine::Apply(self, mutation)
    }
    #[inline]
    fn Update(&mut self, input: PaintUpdateInput<'_, '_>, until: Until) -> PaintUpdateResult {
        NativePaintEngine::Update(self, input, until)
    }
    #[inline]
    fn Query(&self) -> crate::queries::PaintQuery<'_> {
        NativePaintEngine::Query(self)
    }
    #[inline]
    fn Artifact(&self) -> Option<&Arc<PaintArtifact>> {
        NativePaintEngine::Artifact(self)
    }
    #[inline]
    fn ResetForDocument(&mut self) {
        NativePaintEngine::ResetForDocument(self)
    }
    #[inline]
    fn ScrollCullRectAdmission(
        &self,
        layout: &dyn layout::lifecycle::ILayoutEngine,
        document: &layout::lifecycle::LayoutDocument,
        scrollers: &[layout::values::PendingScrollUpdate],
    ) -> Option<ScrollCullRectAdmission> {
        NativePaintEngine::ScrollCullRectAdmission(self, layout, document, scrollers)
    }
    #[inline]
    fn AnimationTargetedNodes(&self) -> &[u64] {
        NativePaintEngine::AnimationTargetedNodes(self)
    }
    #[inline]
    fn CompositedAnimationPropertyBindings(
        &self,
        layout: &layout::result::LayoutPaintOutput<'_>,
        node_ids: &[u64],
    ) -> Vec<prepaint::CompositedAnimationPropertyBinding> {
        NativePaintEngine::CompositedAnimationPropertyBindings(self, layout, node_ids)
    }
    #[inline]
    fn RecordNodeDragImage(
        &mut self,
        layer_client_id: u64,
        bounding_box: PaintRect,
        editing: EditingPaintState,
        lifecycle: &dyn PaintLifecycleObserver,
    ) -> Option<DragImageRecording> {
        NativePaintEngine::RecordNodeDragImage(
            self,
            layer_client_id,
            bounding_box,
            editing,
            lifecycle,
        )
    }
    #[inline]
    fn RecordSelectionDragImage(
        &mut self,
        painting_rect: PaintRect,
        editing: EditingPaintState,
        lifecycle: &dyn PaintLifecycleObserver,
    ) -> Option<DragImageRecording> {
        NativePaintEngine::RecordSelectionDragImage(self, painting_rect, editing, lifecycle)
    }
}

use crate::queries::{
    PaintQueries, ResidentLayerClipOptions, ResidentLayerClipRects, ResidentLayerSelection,
    ResidentPaintHitTest, ResidentPaintLayerOrderCursor,
};
use layout::result::PaintFragmentCursor;

impl PaintQueries for NativePaintEngine {
    #[inline]
    fn CaretEffectNode(
        &self,
    ) -> Option<std::sync::Arc<paint_artifact::paint_property_tree::EffectPaintPropertyNode>> {
        self.document.caret_effect.Node()
    }
    #[inline]
    fn ReverseResidentLayerOrder<'a>(
        &'a self,
        source: PaintFragmentCursor<'a>,
        selection: ResidentLayerSelection,
    ) -> Option<ResidentPaintLayerOrderCursor<'a>> {
        self.ResidentLayerOrder(source, selection, true)
    }
    #[inline]
    fn ResidentLayerOrder<'a>(
        &'a self,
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
    #[inline]
    fn ResidentOverlayControlsAfter<'a>(
        &'a self,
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
    #[inline]
    fn ResidentHitTest<'a>(
        &'a self,
        source: PaintFragmentCursor<'a>,
    ) -> Option<ResidentPaintHitTest<'a>> {
        self.pre_paint.ResidentHitTest(source)
    }
    #[inline]
    fn ResidentLayerHitTest<'a>(
        &'a self,
        source: PaintFragmentCursor<'a>,
    ) -> Option<ResidentPaintHitTest<'a>> {
        self.pre_paint.ResidentLayerHitTest(source)
    }
    #[inline]
    fn CalculateResidentLayerClipRects(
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
