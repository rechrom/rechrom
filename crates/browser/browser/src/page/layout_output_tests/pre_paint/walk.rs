//! A browser-side replacement of the whole walk. Delegate normal
//! operations through the public contract, retaining the same instance.
use super::Probe;
use crate::MemoryAllocator;
use paint::artifact::drag_image::DragImageRecording;
use paint::queries::{
    ResidentLayerClipOptions, ResidentLayerClipRects, ResidentLayerSelection, ResidentPaintHitTest,
    ResidentPaintLayerOrderCursor,
};
use paint::registry::pre_paint::*;
use std::{collections::HashSet, sync::Arc};

impl LocalFrameRoots for Probe<Box<dyn IPrePaintEngine>> {
    fn LocalFrameRoot(&self, owner: u64) -> Option<(PaintFragmentCursor<'_>, bool)> {
        self.1.LocalFrameRoot(owner)
    }
}

impl IPrePaintEngine for Probe<Box<dyn IPrePaintEngine>> {
    fn ResetForDocument(&mut self, owner: MemoryAllocator) {
        self.reset();
        self.1.ResetForDocument(owner);
    }
    fn Walk(
        &mut self,
        root: PaintFragmentSource<'_>,
        source_lease: PaintFragmentLease,
        page: Option<layout::result::PrintPageContent>,
    ) {
        self.update();
        self.1.Walk(root, source_lease, page)
    }
    fn HasScrolledEnough(
        &self,
        fragment: &FragmentPaintData,
        resources: Option<&PaintResources>,
        current: Offset,
    ) -> bool {
        self.1.HasScrolledEnough(fragment, resources, current)
    }
    fn CommitWalk(&mut self) {
        self.1.CommitWalk()
    }
    fn MarkPrePaintRecorded(&mut self) {
        self.1.MarkPrePaintRecorded()
    }
    fn RootNeedsRepaint(&self, root: PaintFragmentCursor<'_>) -> bool {
        self.1.RootNeedsRepaint(root)
    }
    fn PrePaintConsumedSinceRecording(&self) -> bool {
        self.1.PrePaintConsumedSinceRecording()
    }
    fn VisitWalkedOccurrences<'a>(
        &'a self,
        root: PaintFragmentCursor<'a>,
        visit: &mut dyn FnMut(PaintFragmentCursor<'a>, &'a PrePaintFragmentData),
    ) {
        self.1.VisitWalkedOccurrences(root, visit)
    }
    fn Stats(&self) -> &PrePaintUpdateStats {
        self.1.Stats()
    }
    fn TakeLayoutShift(&mut self) -> Vec<LayoutShiftReport> {
        self.1.TakeLayoutShift()
    }
    fn IntersectionObservationState(&self) -> IntersectionObservationState {
        self.1.IntersectionObservationState()
    }
    fn SetVisualViewportState(&mut self, state: PaintVisualViewportState) -> bool {
        self.1.SetVisualViewportState(state)
    }
    fn SetBlockingWheelEventHandlerTargets(&mut self, targets: Arc<[u64]>) -> bool {
        self.1.SetBlockingWheelEventHandlerTargets(targets)
    }
    fn HasLocalFrameViews(&self) -> bool {
        self.1.HasLocalFrameViews()
    }
    fn LocalFrameView(&self, owner_client: u64) -> Option<&EmbeddedLocalFrameView> {
        self.1.LocalFrameView(owner_client)
    }
    fn LocalFramePrePaintCompleted(&self, owner_client: u64) -> bool {
        self.1.LocalFramePrePaintCompleted(owner_client)
    }
    fn SetLocalFrameViews(&mut self, views: &mut dyn Iterator<Item = EmbeddedLocalFrameView>) {
        self.1.SetLocalFrameViews(views)
    }
    fn VisitLocalFrameViews(&self, visit: &mut dyn FnMut(&EmbeddedLocalFrameView)) {
        self.1.VisitLocalFrameViews(visit);
    }
    fn CompositorUpdate(&self) -> (u64, CompositorUpdateCause) {
        let (generation, mut cause) = self.1.CompositorUpdate();
        cause.path = "selected_prepaint";
        (generation, cause)
    }
    fn SetPaintArtifactCompositorNeedsUpdate(&mut self, path: &'static str) {
        self.1.SetPaintArtifactCompositorNeedsUpdate(path)
    }
    fn ViewportClip(&self) -> Option<&Arc<ClipPaintPropertyNode>> {
        self.1.ViewportClip()
    }
    fn ScrollTranslationInputs(&self) -> ScrollTranslationInputs {
        self.1.ScrollTranslationInputs()
    }
    fn UpdateScrollTranslations(&mut self, mut inputs: ScrollTranslationInputs) -> bool {
        let attempts = self.0.scroll_attempts.get();
        self.0.scroll_attempts.set(attempts + 1);
        if attempts == 0 {
            // A malformed batch must leave the previous values intact
            // for the ordinary walk that follows the rejection.
            let before = self.1.ScrollTranslationInputs();
            assert_ne!(before.scroll, inputs.scroll);
            inputs.scroll.values_mut().next_back().unwrap().y = f64::NAN;
            assert!(!self.1.UpdateScrollTranslations(inputs));
            assert_eq!(before.scroll, self.1.ScrollTranslationInputs().scroll);
            return false;
        }
        let applied = self.1.UpdateScrollTranslations(inputs);
        self.0.applied_scroll.set(applied);
        applied
    }
    fn NextPropertyId(&self) -> u64 {
        self.1.NextPropertyId()
    }
    fn ExportCompositorViewport(
        &self,
        root: &FragmentPaintData,
    ) -> Option<PaintCompositorViewport> {
        self.1.ExportCompositorViewport(root)
    }
    fn DirectlyUpdateCompositedAnimationProperties(
        &mut self,
        targeted_nodes: &[u64],
    ) -> Option<DirectCompositedAnimationPropertyUpdate> {
        self.1
            .DirectlyUpdateCompositedAnimationProperties(targeted_nodes)
    }
    fn CompositedAnimationPropertyBindings(
        &self,
        targets: &[(u64, Option<PaintFragmentCursor<'_>>)],
    ) -> Vec<CompositedAnimationPropertyBinding> {
        self.1.CompositedAnimationPropertyBindings(targets)
    }
    fn ValidateLiveClientsForCommittedPaint(&self, clients: &HashSet<u64>) -> HashSet<u64> {
        self.1.ValidateLiveClientsForCommittedPaint(clients)
    }
    fn CommitClients(&mut self, clients: &HashSet<u64>) {
        self.1.CommitClients(clients);
    }
    fn ResidentLayerOrder<'a>(
        &'a self,
        source: PaintFragmentCursor<'a>,
        selection: ResidentLayerSelection,
        controls_after: Option<PaintFragmentCursor<'_>>,
        reverse: bool,
    ) -> Option<ResidentPaintLayerOrderCursor<'a>> {
        self.1
            .ResidentLayerOrder(source, selection, controls_after, reverse)
    }
    fn ResidentHitTest<'a>(
        &'a self,
        source: PaintFragmentCursor<'a>,
    ) -> Option<ResidentPaintHitTest<'a>> {
        self.1.ResidentHitTest(source)
    }
    fn ResidentLayerHitTest<'a>(
        &'a self,
        source: PaintFragmentCursor<'a>,
    ) -> Option<ResidentPaintHitTest<'a>> {
        self.1.ResidentLayerHitTest(source)
    }
    fn CalculateResidentLayerClipRects(
        &self,
        source: PaintFragmentCursor<'_>,
        layer: ResidentPaintHitTest<'_>,
        root: ResidentPaintHitTest<'_>,
        fragment: ResidentPaintHitTest<'_>,
        options: ResidentLayerClipOptions,
    ) -> ResidentLayerClipRects {
        self.1
            .CalculateResidentLayerClipRects(source, layer, root, fragment, options)
    }
    fn WithSpecialPaint(
        &mut self,
        client: u64,
        rect: PaintRect,
        offset: bool,
        record: &mut SpecialPaintRecorder<'_>,
    ) -> Option<DragImageRecording> {
        self.1.WithSpecialPaint(client, rect, offset, record)
    }
}
