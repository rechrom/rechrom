//! Scroll-source query view (wave E family `scroll`).
//!
//! `LayoutEngine::Scroll()` lends a shared view for the read-only queries;
//! `LayoutEngine::ScrollMut()` lends an exclusive view that additionally
//! builds the borrowed scroll sources and commits compositor scroll offsets.
//! The scrollbar-hidden command is `LayoutMutation::Scroll`.

use foundation::CompositorElementId;
use layout_base::engine::scroll::autoscroll_source::{
    NativeAutoscrollLayout, NativeAutoscrollSource, NativeLogicalScrollArea,
};
pub use layout_base::engine::scroll::scroll_source::{
    NativeCompositorScrollUpdate, NativeScrollFrameGeometry, NativeScrollSource,
};
use layout_base::engine::scroll::user_scroll_source::NativeUserScrollSource;
use layout_base::internal::layout_input::Offset;
use layout_base::internal::layout_scrollable_area::NativeScrollbarActivity;
use layout_base::layout_engine::SuppressScrollAnchorScope;

use crate::LayoutEngine;

/// One scroller whose resident PaintLayerScrollableArea took a new offset
/// since the last lifecycle. The offset itself lives only on that area
/// (paint_layer_scrollable_area.h `scroll_offset_`), which already holds it;
/// this entry is the lifecycle's "scroller is dirty" fact
/// (SetNeedsPaintPropertyUpdate) and is never replayed into the area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PendingScrollUpdate {
    pub node_id: u64,
    /// The area's offset before the first change in this batch, the origin
    /// LocalFrameView keeps for its scroll events
    /// (LocalFrameView::SetNeedsEnqueueScrollEvent,
    /// core/frame/local_frame_view.cc).
    pub before: Offset,
}

// Kept: embedders implement this query surface for their own resident state.
pub trait ScrollQueries {
    fn AutoscrollLayoutFor(&self, node_id: u64) -> Option<NativeAutoscrollLayout>;

    fn LogicalScrollLayoutFor(&self, node_id: u64) -> Option<NativeAutoscrollLayout>;

    fn LogicalScrollLayoutView(&self) -> Option<NativeAutoscrollLayout>;

    /// ScrollableArea::GetScrollOffset of `node_id`'s resident
    /// PaintLayerScrollableArea (the LayoutView's for the document element).
    fn ScrollOffset(&self, node_id: u64) -> Option<Offset>;

    /// Element::GetLayoutBoxForScrolling (element.cc scrollLeft / scrollTop /
    /// setScrollLeft / setScrollTop / scrollTo / scrollBy): the node whose
    /// box `node_id`'s scroll APIs scroll, a text field's InnerEditorElement
    /// (HTMLInputElement::GetLayoutBoxForScrolling, html_input_element.cc:
    /// 2613-2617), else `node_id`; None for a text field whose editor has no
    /// box. The caller holds the Document lease.
    fn LayoutBoxForScrollingNode(&self, node_id: u64) -> Option<u64>;

    /// LocalFrameView::LayoutViewport()->VisibleContentRect(
    /// kExcludeScrollbars).size(), as (width, height) in physical pixels
    /// (TreeScope's PointInFrameContentIfVisible).
    fn LayoutViewportVisibleContentSize(&self) -> Option<(i32, i32)>;

    /// LocalFrameView::EnqueueScrollEvents: the scrollers a clamping or
    /// anchoring update moved since the last call (the LayoutView keeps the
    /// queue, so taking it needs no exclusive engine borrow).
    fn TakeScrollEventTargets(&self) -> Vec<u64>;

    /// ScrollingCoordinator::UpdateCompositorScrollOffset's requests
    /// (paint_layer_scrollable_area.cc:478-482): the scroll element id and
    /// current ScrollPosition of every area whose offset changed since the
    /// last call, for PaintArtifactCompositor::DirectlySetScrollOffset (the
    /// LayoutView keeps the queue, so taking it needs no exclusive borrow).
    fn TakeCompositorScrollOffsetUpdates(&self) -> Vec<(CompositorElementId, Offset)>;

    /// Node::GetLayoutObject()->IsScrollContainer() of `node_id`'s box (the
    /// Document's is the LayoutView), as ScrollMarkerGroupData's
    /// NearestScrollContainer reads it.
    fn IsScrollContainer(&self, node_id: u64) -> bool;

    /// Current ScrollTimeline geometry from the resident layout.
    fn ScrollTimelineOffsets(
        &self,
        node_id: u64,
        scroller: layout_style::style::computed_style_constants::TimelineScroller,
        axis: layout_style::style::computed_style_constants::TimelineAxis,
        view_inset: Option<&layout_style::style::timeline_inset::TimelineInset>,
    ) -> Option<layout_base::engine::scroll::scroll_source::NativeScrollTimelineOffsets>;

    /// The ScrollableArea inputs of ScrollMarkerChooser for `node_id`'s area.
    fn ScrollMarkerScroller(
        &self,
        node_id: u64,
    ) -> Option<layout_base::engine::scroll::scroll_source::NativeScrollMarkerScroller>;

    /// ScrollMarkerChooser::GetScrollTargetPosition of `target_id` in
    /// `scroller_id`'s area, for both axes; compute-only.
    fn ScrollMarkerTargetOffset(&self, scroller_id: u64, target_id: u64) -> Option<Offset>;

    fn SuppressScrollAnchoringForNode(&self, anchor_node: Option<u64>)
        -> SuppressScrollAnchorScope;
}

// Kept: embedders implement this query surface for their own resident state.
pub trait ScrollQueriesMut: ScrollQueries {
    fn NativeScrollSource(&mut self, id: u64) -> Option<NativeScrollSource<'_>>;

    fn NativeUserScrollSource<'b>(
        &'b mut self,
        native: &'b NativeLogicalScrollArea,
    ) -> Option<NativeUserScrollSource<'b>>;

    fn NativeAutoscrollSource<'b>(
        &'b mut self,
        object: &'b NativeAutoscrollLayout,
        frame: NativeScrollFrameGeometry,
    ) -> Option<NativeAutoscrollSource<'b>>;

    fn DidCompositorScroll(
        &mut self,
        expected: CompositorElementId,
        position: Offset,
        source_type: scroll_snap::scroll_source_type::ScrollSourceType,
    ) -> Option<NativeCompositorScrollUpdate>;

    /// ScrollableArea::SetScrollOffset on `node_id`'s resident area, now;
    /// the previous offset, or None when the node has no scrollable area.
    fn SetScrollOffset(
        &mut self,
        node_id: u64,
        offset: Offset,
        scroll_type: layout_style::style::scroll_enums::mojom::blink::ScrollType,
    ) -> Option<Offset>;

    /// ScrollMarkerPseudoElement::ScrollIntoView of the ::scroll-marker
    /// `marker_id` in the ::scroll-marker-group box `group_id`'s own
    /// ScrollableArea (LocalFrameView::ExecutePendingScrollMarkerSelectionUpdates).
    fn ScrollSelectedScrollMarkerIntoView(
        &mut self,
        group_id: u64,
        marker_id: u64,
        apply_snap_alignment: bool,
    ) -> Option<layout_base::engine::scroll::scroll_source::NativeScrollResult>;

    fn TakeNativeScrollbarActivities(&mut self) -> Vec<NativeScrollbarActivity>;
}

impl LayoutEngine {
    #[inline]
    pub fn Scroll(&self) -> &dyn ScrollQueries {
        self
    }

    #[inline]
    pub fn ScrollMut(&mut self) -> &mut dyn ScrollQueriesMut {
        self
    }
}

impl ScrollQueries for LayoutEngine {
    #[inline]
    fn AutoscrollLayoutFor(&self, node_id: u64) -> Option<NativeAutoscrollLayout> {
        let (engine, pass) = self.engine.ScrollEngine()?;
        engine.AutoscrollLayoutFor(pass, node_id)
    }
    #[inline]
    fn LogicalScrollLayoutFor(&self, node_id: u64) -> Option<NativeAutoscrollLayout> {
        let (engine, pass) = self.engine.ScrollEngine()?;
        engine.LogicalScrollLayoutFor(pass, node_id)
    }
    #[inline]
    fn LogicalScrollLayoutView(&self) -> Option<NativeAutoscrollLayout> {
        let (engine, pass) = self.engine.ScrollEngine()?;
        engine.LogicalScrollLayoutView(pass)
    }
    #[inline]
    fn ScrollOffset(&self, node_id: u64) -> Option<Offset> {
        self.engine.ScrollOffsetForNode(node_id)
    }
    #[inline]
    fn LayoutBoxForScrollingNode(&self, node_id: u64) -> Option<u64> {
        self.engine.LayoutBoxForScrollingNode(node_id)
    }
    #[inline]
    fn LayoutViewportVisibleContentSize(&self) -> Option<(i32, i32)> {
        self.engine.LayoutViewportVisibleContentSize()
    }
    #[inline]
    fn TakeScrollEventTargets(&self) -> Vec<u64> {
        self.engine.TakeScrollEventTargets()
    }
    #[inline]
    fn TakeCompositorScrollOffsetUpdates(&self) -> Vec<(CompositorElementId, Offset)> {
        self.engine.TakeCompositorScrollOffsetUpdates()
    }
    #[inline]
    fn IsScrollContainer(&self, node_id: u64) -> bool {
        self.engine.ScrollEngine().is_some_and(|(engine, pass)| {
            engine.IsScrollContainer(pass, node_id)
        })
    }
    #[inline]
    fn ScrollTimelineOffsets(
        &self,
        node_id: u64,
        scroller: layout_style::style::computed_style_constants::TimelineScroller,
        axis: layout_style::style::computed_style_constants::TimelineAxis,
        view_inset: Option<&layout_style::style::timeline_inset::TimelineInset>,
    ) -> Option<layout_base::engine::scroll::scroll_source::NativeScrollTimelineOffsets> {
        let (engine, pass) = self.engine.ScrollEngine()?;
        engine.ScrollTimelineOffsets(pass, node_id, scroller, axis, view_inset)
    }
    #[inline]
    fn ScrollMarkerScroller(
        &self,
        node_id: u64,
    ) -> Option<layout_base::engine::scroll::scroll_source::NativeScrollMarkerScroller> {
        let (engine, pass) = self.engine.ScrollEngine()?;
        engine.ScrollMarkerScroller(pass, node_id)
    }
    #[inline]
    fn ScrollMarkerTargetOffset(&self, scroller_id: u64, target_id: u64) -> Option<Offset> {
        let (engine, pass) = self.engine.ScrollEngine()?;
        engine.ScrollMarkerTargetOffset(pass, scroller_id, target_id)
    }
    #[inline]
    fn SuppressScrollAnchoringForNode(
        &self,
        anchor_node: Option<u64>,
    ) -> SuppressScrollAnchorScope {
        self.engine.SuppressScrollAnchoringForNode(anchor_node)
    }
}

impl ScrollQueriesMut for LayoutEngine {
    #[inline]
    fn NativeScrollSource(&mut self, id: u64) -> Option<NativeScrollSource<'_>> {
        self.engine.NativeScrollSource(id)
    }
    #[inline]
    fn NativeUserScrollSource<'b>(
        &'b mut self,
        native: &'b NativeLogicalScrollArea,
    ) -> Option<NativeUserScrollSource<'b>> {
        let (engine, pass) = self.engine.ScrollEngineMut()?;
        engine.NativeUserScrollSource(pass, native)
    }
    #[inline]
    fn NativeAutoscrollSource<'b>(
        &'b mut self,
        object: &'b NativeAutoscrollLayout,
        frame: NativeScrollFrameGeometry,
    ) -> Option<NativeAutoscrollSource<'b>> {
        let (engine, pass) = self.engine.ScrollEngineMut()?;
        engine.NativeAutoscrollSource(pass, object, frame)
    }
    #[inline]
    fn DidCompositorScroll(
        &mut self,
        expected: CompositorElementId,
        position: Offset,
        source_type: scroll_snap::scroll_source_type::ScrollSourceType,
    ) -> Option<NativeCompositorScrollUpdate> {
        let (engine, pass) = self.engine.ScrollEngineMut()?;
        engine.DidCompositorScroll(pass, expected, position, source_type)
    }
    #[inline]
    fn SetScrollOffset(
        &mut self,
        node_id: u64,
        offset: Offset,
        scroll_type: layout_style::style::scroll_enums::mojom::blink::ScrollType,
    ) -> Option<Offset> {
        self.engine.SetScrollOffset(node_id, offset, scroll_type)
    }
    #[inline]
    fn ScrollSelectedScrollMarkerIntoView(
        &mut self,
        group_id: u64,
        marker_id: u64,
        apply_snap_alignment: bool,
    ) -> Option<layout_base::engine::scroll::scroll_source::NativeScrollResult> {
        let (engine, pass) = self.engine.ScrollEngineMut()?;
        engine.ScrollSelectedScrollMarkerIntoView(pass, group_id, marker_id, apply_snap_alignment)
    }
    #[inline]
    fn TakeNativeScrollbarActivities(&mut self) -> Vec<NativeScrollbarActivity> {
        self.engine
            .ScrollEngineMut()
            .map_or_else(Default::default, |(engine, pass)| {
                engine.TakeNativeScrollbarActivities(pass)
            })
    }
}
