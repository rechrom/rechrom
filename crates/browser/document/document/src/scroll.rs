//! Marker state, validation and event ordering on the resident document.
use crate::{DocumentEngine, IDocumentEngine};
use layout::values::Offset;

impl DocumentEngine {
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
