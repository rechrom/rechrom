//! The PrePaint instance owns the retained walk and the live property trees.
//! Layout cursors and the recording's resource catalogs are only borrowed.
use crate::paint_engine::drag_image::DragImageRecording;
use crate::queries::{
    ResidentLayerClipOptions, ResidentLayerClipRects, ResidentLayerSelection, ResidentPaintHitTest,
    ResidentPaintLayerOrderCursor,
};
pub use dom_values::intersection_observation_state::IntersectionObservationState;
pub use layout::result::{FragmentPaintData, PaintFragmentCursor, PaintFragmentLease};
use memory_allocator::MemoryAllocator;
pub use paint_artifact::paint_property_tree::{
    ClipPaintPropertyNode, CompositorUpdateCause, EffectPaintPropertyNode, PaintPropertyChangeType,
    PaintPropertyOwner, PaintPropertyRole,
    PropertyTreeState, ScrollPaintPropertyNode, TransformPaintPropertyNode,
};
pub use paint_artifact::{CullRect, PaintResult};
pub use paint_artifact::{PaintCompositorViewport, PaintRect, PaintVisualViewportState};
pub use paint_walk::paint_layer_painter::LocalFrameRoots;
pub use foundation::PaintInvalidationReason;
pub use paint_input_types::{layout_input::Offset, PaintResources};
pub use prepaint::{
    cull_rect_updater::{
        CullRectDecisionInputs, CullRectUpdater, FragmentCullRects, ICullRectUpdater, InfiniteCullRectDecision,
    },
    paint_invalidator::{
        BackgroundInvalidation, BackgroundInvalidationType, BoxPaintInvalidator, CellAncestorUpdate,
        IBoxInvalidationEngine, ICellInvalidationEngine, IObjectInvalidationEngine,
        ObjectPaintInvalidator, TableCellPaintInvalidator,
        IPaintInvalidator, PaintInvalidationInput, PaintInvalidator, PaintInvalidatorContext,
    },
    pre_paint_tree_walk::{
        ChildTransformContext, FragmentGeometry, IPaintPropertyTreeBuilder,
        PaintPropertyTreeBuilder, PaintPropertyUpdate, PropertyTreeState as FragmentPropertyState,
    },
};
pub use prepaint::{
    fragment_data::PrePaintFragmentData, layout_shift_tracker::LayoutShiftReport,
    pre_paint_tree_walk::EmbeddedLocalFrameView, CompositedAnimationPropertyBinding,
    DirectCompositedAnimationPropertyUpdate, PaintFragmentSource,
    PrePaintTreeWalk as PrePaintEngine, PrePaintUpdateStats, ScrollTranslationInputs,
};
use std::{collections::HashSet, sync::Arc};

/// The special paint scope lends the requested layer and root, then restores
/// their normal paint state before returning. The recorder runs at most once.
pub type SpecialPaintRecorder<'a> = dyn for<'n> FnMut(
        PaintFragmentCursor<'n>,
        PaintFragmentCursor<'n>,
        &'n dyn LocalFrameRoots,
    ) -> DragImageRecording
    + 'a;

// Kept: LocalFrameView PrePaint, independently supplied by the embedding.
pub trait IPrePaintEngine: LocalFrameRoots {
    /// Drop document leases and cached walk state while retaining the selected engine.
    fn ResetForDocument(&mut self, owner: MemoryAllocator);
    fn Walk(
        &mut self,
        root: PaintFragmentSource<'_>,
        source_lease: PaintFragmentLease,
        page: Option<layout::result::PrintPageContent>,
    );
    /// Query the same cull policy used for a full walk before admitting a scroll-only update.
    fn HasScrolledEnough(
        &self,
        fragment: &FragmentPaintData,
        resources: Option<&PaintResources>,
        current: Offset,
    ) -> bool;
    fn CommitWalk(&mut self);
    fn MarkPrePaintRecorded(&mut self);
    fn RootNeedsRepaint(&self, root: PaintFragmentCursor<'_>) -> bool;
    fn PrePaintConsumedSinceRecording(&self) -> bool;
    fn VisitWalkedOccurrences<'a>(
        &'a self,
        root: PaintFragmentCursor<'a>,
        visit: &mut dyn FnMut(PaintFragmentCursor<'a>, &'a PrePaintFragmentData),
    );
    fn Stats(&self) -> &PrePaintUpdateStats;
    fn TakeLayoutShift(&mut self) -> Vec<LayoutShiftReport>;
    fn IntersectionObservationState(&self) -> IntersectionObservationState;

    // LocalFrameView inputs and embedded frame traversal.
    fn SetVisualViewportState(&mut self, state: PaintVisualViewportState) -> bool;
    fn SetBlockingWheelEventHandlerTargets(&mut self, targets: Arc<[u64]>) -> bool;
    fn HasLocalFrameViews(&self) -> bool;
    fn LocalFrameView(&self, owner_client: u64) -> Option<&EmbeddedLocalFrameView>;
    fn LocalFramePrePaintCompleted(&self, owner_client: u64) -> bool;
    fn SetLocalFrameViews(&mut self, views: &mut dyn Iterator<Item = EmbeddedLocalFrameView>);
    fn VisitLocalFrameViews(&self, visit: &mut dyn FnMut(&EmbeddedLocalFrameView));

    // The walk owns all writes to live property nodes, including between frames.
    fn CompositorUpdate(&self) -> (u64, CompositorUpdateCause);
    fn SetPaintArtifactCompositorNeedsUpdate(&mut self, path: &'static str);
    fn ViewportClip(&self) -> Option<&Arc<ClipPaintPropertyNode>>;
    fn ScrollTranslationInputs(&self) -> ScrollTranslationInputs;
    /// False requests ordinary PrePaint. A rejected batch changes no slots.
    fn UpdateScrollTranslations(&mut self, inputs: ScrollTranslationInputs) -> bool;
    fn NextPropertyId(&self) -> u64;
    fn ExportCompositorViewport(&self, root: &FragmentPaintData)
        -> Option<PaintCompositorViewport>;
    fn DirectlyUpdateCompositedAnimationProperties(
        &mut self,
        targeted_nodes: &[u64],
    ) -> Option<DirectCompositedAnimationPropertyUpdate>;
    fn CompositedAnimationPropertyBindings(
        &self,
        targets: &[(u64, Option<PaintFragmentCursor<'_>>)],
    ) -> Vec<CompositedAnimationPropertyBinding>;

    // Commit, hit testing and special recordings read the resident occurrences.
    fn ValidateLiveClientsForCommittedPaint(&self, clients: &HashSet<u64>) -> HashSet<u64>;
    fn CommitClients(&mut self, clients: &HashSet<u64>);
    fn ResidentLayerOrder<'a>(
        &'a self,
        source: PaintFragmentCursor<'a>,
        selection: ResidentLayerSelection,
        controls_after: Option<PaintFragmentCursor<'_>>,
        reverse: bool,
    ) -> Option<ResidentPaintLayerOrderCursor<'a>>;
    fn ResidentHitTest<'a>(
        &'a self,
        source: PaintFragmentCursor<'a>,
    ) -> Option<ResidentPaintHitTest<'a>>;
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
    fn WithSpecialPaint(
        &mut self,
        client: u64,
        rect: PaintRect,
        offset: bool,
        record: &mut SpecialPaintRecorder<'_>,
    ) -> Option<DragImageRecording>;
}

impl IPrePaintEngine for PrePaintEngine {
    fn ResetForDocument(&mut self, owner: MemoryAllocator) {
        PrePaintEngine::ResetForDocument(self, owner);
    }
    fn Walk(
        &mut self,
        root: PaintFragmentSource<'_>,
        source_lease: PaintFragmentLease,
        page: Option<layout::result::PrintPageContent>,
    ) {
        PrePaintEngine::Walk(self, root, source_lease, page)
    }
    fn HasScrolledEnough(
        &self,
        fragment: &FragmentPaintData,
        resources: Option<&PaintResources>,
        current: Offset,
    ) -> bool {
        PrePaintEngine::HasScrolledEnough(self, fragment, resources, current)
    }
    fn CommitWalk(&mut self) {
        PrePaintEngine::CommitWalk(self)
    }
    fn MarkPrePaintRecorded(&mut self) {
        PrePaintEngine::MarkPrePaintRecorded(self)
    }
    fn RootNeedsRepaint(&self, root: PaintFragmentCursor<'_>) -> bool {
        PrePaintEngine::RootNeedsRepaint(self, root)
    }
    fn PrePaintConsumedSinceRecording(&self) -> bool {
        PrePaintEngine::PrePaintConsumedSinceRecording(self)
    }
    fn VisitWalkedOccurrences<'a>(
        &'a self,
        root: PaintFragmentCursor<'a>,
        visit: &mut dyn FnMut(PaintFragmentCursor<'a>, &'a PrePaintFragmentData),
    ) {
        PrePaintEngine::VisitWalkedOccurrences(self, root, visit)
    }
    fn Stats(&self) -> &PrePaintUpdateStats {
        PrePaintEngine::Stats(self)
    }
    fn TakeLayoutShift(&mut self) -> Vec<LayoutShiftReport> {
        PrePaintEngine::TakeLayoutShift(self)
    }
    fn IntersectionObservationState(&self) -> IntersectionObservationState {
        PrePaintEngine::IntersectionObservationState(self)
    }
    fn SetVisualViewportState(&mut self, state: PaintVisualViewportState) -> bool {
        PrePaintEngine::SetVisualViewportState(self, state)
    }
    fn SetBlockingWheelEventHandlerTargets(&mut self, targets: Arc<[u64]>) -> bool {
        PrePaintEngine::SetBlockingWheelEventHandlerTargets(self, targets)
    }
    fn HasLocalFrameViews(&self) -> bool {
        PrePaintEngine::HasLocalFrameViews(self)
    }
    fn LocalFrameView(&self, owner_client: u64) -> Option<&EmbeddedLocalFrameView> {
        PrePaintEngine::LocalFrameView(self, owner_client)
    }
    fn LocalFramePrePaintCompleted(&self, owner_client: u64) -> bool {
        PrePaintEngine::LocalFramePrePaintCompleted(self, owner_client)
    }
    fn SetLocalFrameViews(&mut self, views: &mut dyn Iterator<Item = EmbeddedLocalFrameView>) {
        PrePaintEngine::SetLocalFrameViews(self, views)
    }
    fn VisitLocalFrameViews(&self, visit: &mut dyn FnMut(&EmbeddedLocalFrameView)) {
        self.LocalFrameViews().for_each(visit);
    }
    fn CompositorUpdate(&self) -> (u64, CompositorUpdateCause) {
        PrePaintEngine::CompositorUpdate(self)
    }
    fn SetPaintArtifactCompositorNeedsUpdate(&mut self, path: &'static str) {
        PrePaintEngine::SetPaintArtifactCompositorNeedsUpdate(self, path)
    }
    fn ViewportClip(&self) -> Option<&Arc<ClipPaintPropertyNode>> {
        PrePaintEngine::ViewportClip(self)
    }
    fn ScrollTranslationInputs(&self) -> ScrollTranslationInputs {
        PrePaintEngine::ScrollTranslationInputs(self)
    }
    fn UpdateScrollTranslations(&mut self, inputs: ScrollTranslationInputs) -> bool {
        PrePaintEngine::UpdateScrollTranslations(self, inputs)
    }
    fn NextPropertyId(&self) -> u64 {
        PrePaintEngine::NextPropertyId(self)
    }
    fn ExportCompositorViewport(
        &self,
        root: &FragmentPaintData,
    ) -> Option<PaintCompositorViewport> {
        PrePaintEngine::ExportCompositorViewport(self, root)
    }
    fn DirectlyUpdateCompositedAnimationProperties(
        &mut self,
        targeted_nodes: &[u64],
    ) -> Option<DirectCompositedAnimationPropertyUpdate> {
        PrePaintEngine::DirectlyUpdateCompositedAnimationProperties(self, targeted_nodes)
    }
    fn CompositedAnimationPropertyBindings(
        &self,
        targets: &[(u64, Option<PaintFragmentCursor<'_>>)],
    ) -> Vec<CompositedAnimationPropertyBinding> {
        PrePaintEngine::CompositedAnimationPropertyBindings(self, targets)
    }
    fn ValidateLiveClientsForCommittedPaint(&self, clients: &HashSet<u64>) -> HashSet<u64> {
        PrePaintEngine::ValidateLiveClientsForCommittedPaint(self, clients)
    }
    fn CommitClients(&mut self, clients: &HashSet<u64>) {
        PrePaintEngine::CommitClients(self, clients.iter().copied());
    }
    fn ResidentLayerOrder<'a>(
        &'a self,
        source: PaintFragmentCursor<'a>,
        selection: ResidentLayerSelection,
        controls_after: Option<PaintFragmentCursor<'_>>,
        reverse: bool,
    ) -> Option<ResidentPaintLayerOrderCursor<'a>> {
        PrePaintEngine::ResidentLayerOrder(self, source, selection, controls_after, reverse)
    }
    fn ResidentHitTest<'a>(
        &'a self,
        source: PaintFragmentCursor<'a>,
    ) -> Option<ResidentPaintHitTest<'a>> {
        PrePaintEngine::ResidentHitTest(self, source)
    }
    fn ResidentLayerHitTest<'a>(
        &'a self,
        source: PaintFragmentCursor<'a>,
    ) -> Option<ResidentPaintHitTest<'a>> {
        PrePaintEngine::ResidentLayerHitTest(self, source)
    }
    fn CalculateResidentLayerClipRects(
        &self,
        source: PaintFragmentCursor<'_>,
        layer: ResidentPaintHitTest<'_>,
        root: ResidentPaintHitTest<'_>,
        fragment: ResidentPaintHitTest<'_>,
        options: ResidentLayerClipOptions,
    ) -> ResidentLayerClipRects {
        PrePaintEngine::CalculateResidentLayerClipRects(
            self, source, layer, root, fragment, options,
        )
    }
    fn WithSpecialPaint(
        &mut self,
        client: u64,
        rect: PaintRect,
        offset: bool,
        record: &mut SpecialPaintRecorder<'_>,
    ) -> Option<DragImageRecording> {
        PrePaintEngine::WithSpecialPaint(self, client, rect, offset, |layer, root, frames| {
            record(layer, root, frames)
        })
    }
}
