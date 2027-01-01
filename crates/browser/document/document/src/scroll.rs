//! Marker state, validation and event ordering on the resident document.
use crate::{DocumentEngine, IDocumentEngine};
use foundation::LifecycleInvalidation;
use layout::values::Offset;

impl DocumentEngine {
    /// ScrollableArea::SetScrollOffset (core/scroll/scrollable_area.cc) ->
    /// PaintLayerScrollableArea::UpdateScrollOffset
    /// (core/paint/paint_layer_scrollable_area.cc:427-509), after Layout
    /// moved the resident area from `before` to `offset`: the scroll event
    /// is enqueued (EnqueueScrollEventIfNeeded ->
    /// Document::EnqueueScrollEventForNode) and the paint-property update
    /// waits for the next lifecycle. An unchanged offset changes nothing.
    /// The area already took the offset and its scroll type; the queue keeps
    /// only that the scroller is dirty.
    pub(crate) fn DidSetScrollOffset(
        &self,
        target_node_id: u64,
        before: Offset,
        offset: Offset,
    ) -> LifecycleInvalidation {
        // ScrollableArea::SetScrollOffsetInternal (scrollable_area.cc:
        // 318-326): a scroll that is not a scroll marker's targeted scroll
        // stops the group pinning its activated marker.
        self.UnPinScrollMarkerGroup(target_node_id);
        if !self.DidScroll(target_node_id, before, offset) {
            return LifecycleInvalidation::NONE;
        }
        self.components
            .scroll
            .QueueUpdate(target_node_id, before, false);
        // scrollable_area.cc:406: UpdateScrollMarkers after the offset moved.
        self.UpdateScrollMarkers(target_node_id);
        LifecycleInvalidation::SCROLL_OFFSET
    }

    /// ScrollableArea::DidCompositorScroll (core/scroll/scrollable_area.cc)
    /// for an area Layout already moved from `before` to `offset`: the impl
    /// thread applied `offset`. An unchanged offset fires no scroll event,
    /// but the compositor acknowledgement must still reach the retained
    /// fragment/property state, so the update is queued either way.
    pub(crate) fn DidCompositorScroll(
        &self,
        target_node_id: u64,
        before: Offset,
        offset: Offset,
        is_local_root: bool,
    ) -> LifecycleInvalidation {
        // Only the local root has a retained paint-property queue. The
        // child frame schedules a repaint after the compositor commit.
        if !is_local_root {
            if before != offset {
                self.EnqueueScrollEventForScroller(target_node_id);
                return LifecycleInvalidation::PAINT;
            }
            return LifecycleInvalidation::NONE;
        }
        // ScrollableArea::DidCompositorScroll (scrollable_area.cc:1100-1116)
        // sets the offset as a targeted scroll while the group's marker is
        // pinned, so it never unpins; a moved offset updates the markers
        // (SetScrollOffsetInternal, scrollable_area.cc:406).
        if self.DidScroll(target_node_id, before, offset) {
            self.UpdateScrollMarkers(target_node_id);
        }
        self.components
            .scroll
            .QueueUpdate(target_node_id, before, true);
        LifecycleInvalidation::SCROLL_OFFSET
    }
    /// ScrollMarkerGroupPseudoElement::UnPinSelectedMarker of the scroller's
    /// group (scroll_marker_group_pseudo_element.cc:161-163).
    pub(crate) fn UnPinScrollMarkerGroup(&self, target_node_id: u64) {
        let mut dom = self.dom.borrow_mut();
        let document = dom.GetDocumentMut();
        if document.HasScrollMarkerGroupData() {
            document.UnPinScrollMarkerGroupForScroller(target_node_id);
        }
    }

    /// ScrollableArea::UpdateScrollMarkers (scrollable_area.cc:264,406,573 ->
    /// PaintLayerScrollableArea::UpdateScrollMarkers, paint_layer_scrollable_
    /// area.cc:3662-3670) for a scroller whose resident area moved: its
    /// group chooses its selected marker again at the next post-layout
    /// snapshot. The area moved, so its box exists and scrolls.
    pub(crate) fn UpdateScrollMarkers(&self, target_node_id: u64) {
        let mut dom = self.dom.borrow_mut();
        let document = dom.GetDocumentMut();
        if document.HasScrollMarkerGroupData() {
            document.UpdateScrollMarkersForScroller(target_node_id, true, true);
        }
    }

    /// Whether the scroller moved; when it did, trace it and enqueue its
    /// scroll event.
    pub(crate) fn DidScroll(&self, target_node_id: u64, before: Offset, offset: Offset) -> bool {
        if !offset.x.is_finite() || !offset.y.is_finite() {
            dom::error::invalid_argument("invalid scroll mutation");
        }
        let event_target = {
            let owner = self.dom.borrow();
            let tree = owner.GetDocument();
            let Some(index) = tree.FindNodeById(target_node_id) else {
                dom::error::invalid_argument("invalid scroll mutation");
            };
            if before == offset {
                return false;
            }
            self.SelectScrollTarget(tree, index)
        };
        browser_tracing::instant(
            "input",
            "ScrollApplied",
            &[
                ("scroll_node", target_node_id as f64),
                ("before_x", before.x),
                ("before_y", before.y),
                ("offset_x", offset.x),
                ("offset_y", offset.y),
                ("delta_x", offset.x - before.x),
                ("delta_y", offset.y - before.y),
            ],
        );
        if let Some(target) = event_target {
            self.EnqueueScrollEventForNode(target);
        }
        true
    }
}
