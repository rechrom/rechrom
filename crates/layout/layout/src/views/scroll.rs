//! Scroll-source query view (wave E family `scroll`).
//!
//! [`ScrollQueries`] borrows the facade for one call chain and forwards the
//! native scroll, user-scroll and autoscroll source constructors plus the
//! read-only scroll layout queries to the core engine. It owns no state and
//! adds no indirection: every method is `#[inline]` and allocation-free
//! beyond what the core entry point itself returns.
//!
//! `LayoutEngine::Scroll()` lends a shared view for the read-only queries;
//! `LayoutEngine::ScrollMut()` lends an exclusive view that additionally
//! builds the borrowed scroll sources and commits compositor scroll offsets.
//! The scrollbar-hidden command is `LayoutMutation::Scroll`.

use std::ops::Deref;

use foundation::CompositorElementId;
use layout_base::internal::layout_input::Offset;
use layout_base::internal::layout_scrollable_area::NativeScrollbarActivity;
use layout_base::layout_engine::SuppressScrollAnchorScope;
use layout_base::engine::scroll::autoscroll_source::{
    NativeAutoscrollLayout, NativeAutoscrollSource, NativeLogicalScrollArea,
};
use layout_base::engine::scroll::scroll_source::{
    NativeCompositorScrollUpdate, NativeScrollFrameGeometry, NativeScrollSource,
};
use layout_base::engine::scroll::user_scroll_source::NativeUserScrollSource;

use crate::LayoutEngine;

/// Borrowed scroll query view over the facade. `E` is `&LayoutEngine` for
/// [`LayoutEngine::Scroll`] and `&mut LayoutEngine` for
/// [`LayoutEngine::ScrollMut`].
pub struct ScrollQueries<E> {
    engine: E,
}

impl LayoutEngine {
    /// Read-only scroll layout queries.
    #[inline]
    pub fn Scroll(&self) -> ScrollQueries<&'_ LayoutEngine> {
        ScrollQueries { engine: self }
    }

    /// Scroll sources and compositor scroll commits, which need the engine
    /// exclusively; also offers every read-only query of [`Self::Scroll`].
    #[inline]
    pub fn ScrollMut(&mut self) -> ScrollQueries<&'_ mut LayoutEngine> {
        ScrollQueries { engine: self }
    }
}

impl<E: Deref<Target = LayoutEngine>> ScrollQueries<E> {
    #[inline]
    pub fn AutoscrollLayoutFor(&self, node_id: u64) -> Option<NativeAutoscrollLayout> {
        self.engine.engine.AutoscrollLayoutFor(node_id)
    }

    #[inline]
    pub fn LogicalScrollLayoutFor(&self, node_id: u64) -> Option<NativeAutoscrollLayout> {
        self.engine.engine.LogicalScrollLayoutFor(node_id)
    }

    #[inline]
    pub fn LogicalScrollLayoutView(&self) -> Option<NativeAutoscrollLayout> {
        self.engine.engine.LogicalScrollLayoutView()
    }

    /// ScrollableArea::GetScrollOffset of `node_id`'s resident
    /// PaintLayerScrollableArea (the LayoutView's for the document element).
    #[inline]
    pub fn ScrollOffset(&self, node_id: u64) -> Option<Offset> {
        self.engine.engine.ScrollOffsetForNode(node_id)
    }

    /// Element::GetLayoutBoxForScrolling (element.cc scrollLeft / scrollTop /
    /// setScrollLeft / setScrollTop / scrollTo / scrollBy): the node whose
    /// box `node_id`'s scroll APIs scroll, a text field's InnerEditorElement
    /// (HTMLInputElement::GetLayoutBoxForScrolling, html_input_element.cc:
    /// 2613-2617), else `node_id`; None for a text field whose editor has no
    /// box. The caller holds the Document lease.
    #[inline]
    pub fn LayoutBoxForScrollingNode(&self, node_id: u64) -> Option<u64> {
        self.engine.engine.LayoutBoxForScrollingNode(node_id)
    }

    /// LocalFrameView::LayoutViewport()->VisibleContentRect(
    /// kExcludeScrollbars).size(), as (width, height) in physical pixels
    /// (TreeScope's PointInFrameContentIfVisible).
    #[inline]
    pub fn LayoutViewportVisibleContentSize(&self) -> Option<(i32, i32)> {
        self.engine.engine.LayoutViewportVisibleContentSize()
    }

    /// LocalFrameView::EnqueueScrollEvents: the scrollers a clamping or
    /// anchoring update moved since the last call (the LayoutView keeps the
    /// queue, so taking it needs no exclusive engine borrow).
    #[inline]
    pub fn TakeScrollEventTargets(&self) -> Vec<u64> {
        self.engine.engine.TakeScrollEventTargets()
    }

    /// ScrollingCoordinator::UpdateCompositorScrollOffset's requests
    /// (paint_layer_scrollable_area.cc:478-482): the scroll element id and
    /// current ScrollPosition of every area whose offset changed since the
    /// last call, for PaintArtifactCompositor::DirectlySetScrollOffset (the
    /// LayoutView keeps the queue, so taking it needs no exclusive borrow).
    #[inline]
    pub fn TakeCompositorScrollOffsetUpdates(&self) -> Vec<(CompositorElementId, Offset)> {
        self.engine.engine.TakeCompositorScrollOffsetUpdates()
    }

    /// Node::GetLayoutObject()->IsScrollContainer() of `node_id`'s box (the
    /// Document's is the LayoutView), as ScrollMarkerGroupData's
    /// NearestScrollContainer reads it.
    #[inline]
    pub fn IsScrollContainer(&self, node_id: u64) -> bool {
        self.engine.engine.IsScrollContainerForNode(node_id)
    }

    /// The ScrollableArea inputs of ScrollMarkerChooser for `node_id`'s area.
    #[inline]
    pub fn ScrollMarkerScroller(
        &self,
        node_id: u64,
    ) -> Option<layout_base::engine::scroll::scroll_source::NativeScrollMarkerScroller> {
        self.engine.engine.ScrollMarkerScroller(node_id)
    }

    /// ScrollMarkerChooser::GetScrollTargetPosition of `target_id` in
    /// `scroller_id`'s area, for both axes; compute-only.
    #[inline]
    pub fn ScrollMarkerTargetOffset(&self, scroller_id: u64, target_id: u64) -> Option<Offset> {
        self.engine.engine.ScrollMarkerTargetOffset(scroller_id, target_id)
    }

    #[inline]
    pub fn SuppressScrollAnchoringForNode(
        &self,
        anchor_node: Option<u64>,
    ) -> SuppressScrollAnchorScope {
        self.engine.engine.SuppressScrollAnchoringForNode(anchor_node)
    }
}

impl<'a> ScrollQueries<&'a mut LayoutEngine> {
    #[inline]
    pub fn NativeScrollSource(self, id: u64) -> Option<NativeScrollSource<'a>> {
        let ScrollQueries { engine } = self;
        engine.engine.NativeScrollSource(id)
    }

    #[inline]
    pub fn NativeUserScrollSource<'b>(
        self,
        native: &'b NativeLogicalScrollArea,
    ) -> Option<NativeUserScrollSource<'b>>
    where
        'a: 'b,
    {
        let ScrollQueries { engine } = self;
        engine.engine.NativeUserScrollSource(native)
    }

    #[inline]
    pub fn NativeAutoscrollSource<'b>(
        self,
        object: &'b NativeAutoscrollLayout,
        frame: NativeScrollFrameGeometry,
    ) -> Option<NativeAutoscrollSource<'b>>
    where
        'a: 'b,
    {
        let ScrollQueries { engine } = self;
        engine.engine.NativeAutoscrollSource(object, frame)
    }

    #[inline]
    pub fn DidCompositorScroll(
        self,
        expected: CompositorElementId,
        position: Offset,
        source_type: scroll_snap::scroll_source_type::ScrollSourceType,
    ) -> Option<NativeCompositorScrollUpdate> {
        let ScrollQueries { engine } = self;
        engine
            .engine
            .DidCompositorScroll(expected, position, source_type)
    }

    /// ScrollableArea::SetScrollOffset on `node_id`'s resident area, now;
    /// the previous offset, or None when the node has no scrollable area.
    #[inline]
    pub fn SetScrollOffset(
        self,
        node_id: u64,
        offset: Offset,
        scroll_type: layout_style::style::scroll_enums::mojom::blink::ScrollType,
    ) -> Option<Offset> {
        let ScrollQueries { engine } = self;
        engine.engine.SetScrollOffset(node_id, offset, scroll_type)
    }

    /// ScrollMarkerPseudoElement::ScrollIntoView of the ::scroll-marker
    /// `marker_id` in the ::scroll-marker-group box `group_id`'s own
    /// ScrollableArea (LocalFrameView::ExecutePendingScrollMarkerSelectionUpdates).
    #[inline]
    pub fn ScrollSelectedScrollMarkerIntoView(
        self,
        group_id: u64,
        marker_id: u64,
        apply_snap_alignment: bool,
    ) -> Option<layout_base::engine::scroll::scroll_source::NativeScrollResult> {
        let ScrollQueries { engine } = self;
        engine
            .engine
            .ScrollSelectedScrollMarkerIntoView(group_id, marker_id, apply_snap_alignment)
    }

    #[inline]
    pub fn TakeNativeScrollbarActivities(self) -> Vec<NativeScrollbarActivity> {
        let ScrollQueries { engine } = self;
        engine.engine.TakeNativeScrollbarActivities()
    }
}
