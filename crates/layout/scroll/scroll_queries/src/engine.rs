use foundation::{CompositorElementId, DynamicTo};
use layout_base::{
    engine::scroll::{
        autoscroll_source::{
            NativeAutoscrollLayout, NativeAutoscrollSource, NativeLogicalScrollArea,
        },
        page_scale_geometry::NativePageScaleGeometry,
        scroll_source::{
            NativeCompositorScrollArea, NativeCompositorScrollUpdate, NativeScrollFrameGeometry,
            NativeScrollMarkerScroller, NativeScrollResult, NativeScrollSource,
            NativeScrollTimelineOffsets, ScrollAlignment,
        },
        user_scroll_source::NativeUserScrollSource,
        wheel_scrollable_traversal::NativeWheelScrollableAreaTraversal,
    },
    internal::{
        layout_box::LayoutBox, layout_input::Offset, layout_object::LayoutObject,
        layout_scrollable_area::NativeScrollbarActivity, layout_view::LayoutView,
        scroll_types::IncludeScrollbarsInRect,
    },
    layout_engine::{
        ILayoutScrollEngine, IScrollMarkerEngine, IScrollTimelineEngine, LayoutRead, LayoutWrite,
        ScrollMutation,
    },
};

pub struct LayoutScrollEngine {
    timelines: Box<dyn IScrollTimelineEngine>,
    markers: Box<dyn IScrollMarkerEngine>,
}
impl LayoutScrollEngine {
    pub fn new(
        timelines: Box<dyn IScrollTimelineEngine>,
        markers: Box<dyn IScrollMarkerEngine>,
    ) -> Self {
        Self { timelines, markers }
    }
    fn ScrollerBox<'a>(&self, pass: LayoutRead<'a>, node_id: u64) -> Option<&'a LayoutBox> {
        let object = pass.Tree()?.GetScrollerObjectForNode(node_id)?;
        unsafe { DynamicTo::<LayoutBox>(object).as_ref() }
    }
}
impl Default for LayoutScrollEngine {
    fn default() -> Self {
        Self::new(
            Box::new(scroll_timelines::ScrollTimelineEngine),
            Box::new(scroll_markers::ScrollMarkerEngine),
        )
    }
}

impl ILayoutScrollEngine for LayoutScrollEngine {
    fn Apply(&self, pass: LayoutWrite<'_>, mutation: ScrollMutation) -> bool {
        match mutation {
            ScrollMutation::UpdateScrollbarsHiddenIfOverlay { node_id, hidden } => {
                pass.UpdateScrollbarsHiddenIfOverlay(node_id, hidden)
            }
            ScrollMutation::SetAutoscrollController(controller) => {
                pass.SetAutoscrollController(controller);
                false
            }
        }
    }
    fn AutoscrollLayoutFor(
        &self,
        pass: LayoutRead<'_>,
        node_id: u64,
    ) -> Option<NativeAutoscrollLayout> {
        pass.RetainScrollLayout(Some(node_id))
    }
    fn LogicalScrollLayoutFor(
        &self,
        pass: LayoutRead<'_>,
        node_id: u64,
    ) -> Option<NativeAutoscrollLayout> {
        self.AutoscrollLayoutFor(pass, node_id)
    }
    fn LogicalScrollLayoutView(&self, pass: LayoutRead<'_>) -> Option<NativeAutoscrollLayout> {
        pass.RetainScrollLayout(None)
    }
    fn IsScrollContainer(&self, pass: LayoutRead<'_>, node_id: u64) -> bool {
        pass.WithLayoutTables(|| {
            pass.Tree()
                .and_then(|tree| tree.GetLayoutObjectForNode(node_id))
                .is_some_and(|object| self.markers.IsScrollContainer(object))
        })
    }
    fn ScrollMarkerTargetAlignment(
        &self,
        target: &LayoutObject,
    ) -> (ScrollAlignment, ScrollAlignment) {
        self.markers.TargetAlignment(target)
    }
    fn ScrollTimelineOffsets(
        &self,
        pass: LayoutRead<'_>,
        node_id: u64,
        scroller: style_values::TimelineScroller,
        axis: style_values::TimelineAxis,
        view_inset: Option<&style_values::TimelineInset>,
    ) -> Option<NativeScrollTimelineOffsets> {
        pass.WithLayoutTables(|| {
            self.timelines
                .Offsets(pass.Tree()?, node_id, scroller, axis, view_inset)
        })
    }
    fn ScrollMarkerScroller(
        &self,
        pass: LayoutRead<'_>,
        node_id: u64,
    ) -> Option<NativeScrollMarkerScroller> {
        pass.WithLayoutTables(|| self.markers.Scroller(self.ScrollerBox(pass, node_id)?))
    }
    /// ScrollMarkerChooser::GetScrollTargetPosition (scroll_marker_group_data.cc:83-125).
    /// The caller passes the originating element for a ::scroll-marker.
    fn ScrollMarkerTargetOffset(
        &self,
        pass: LayoutRead<'_>,
        scroller_id: u64,
        target_id: u64,
    ) -> Option<Offset> {
        pass.WithLayoutTables(|| {
            let scroller_box = self.ScrollerBox(pass, scroller_id)?;
            let target = pass.Tree()?.GetLayoutObjectForNode(target_id)?;
            let (align_x, align_y) = self.ScrollMarkerTargetAlignment(target);
            let style = target.StyleRef();
            let margin = style.ScrollMarginStrut();
            let rect = target.AbsoluteBoundingBoxRectForScrollIntoView();
            let offset = scroller_box.ScrollOffsetToExpose(rect, margin, align_x, align_y)?;
            Some(Offset {
                x: f64::from(offset.x()),
                y: f64::from(offset.y()),
            })
        })
    }
    fn NativeScrollSource<'b>(
        &self,
        pass: LayoutWrite<'b>,
        id: u64,
    ) -> Option<NativeScrollSource<'b>> {
        pass.BorrowScrollSource(id, NativeScrollFrameGeometry::default())
    }
    fn NativeUserScrollSource<'b>(
        &self,
        pass: LayoutWrite<'b>,
        native: &'b NativeLogicalScrollArea,
    ) -> Option<NativeUserScrollSource<'b>> {
        pass.BorrowUserScrollSource(native)
    }
    fn NativeAutoscrollSource<'b>(
        &self,
        pass: LayoutWrite<'b>,
        object: &'b NativeAutoscrollLayout,
        frame: NativeScrollFrameGeometry,
    ) -> Option<NativeAutoscrollSource<'b>> {
        pass.BorrowAutoscrollSource(object, frame)
    }
    fn DidCompositorScroll(
        &self,
        pass: LayoutWrite<'_>,
        expected: CompositorElementId,
        position: Offset,
        _source_type: scroll_snap::scroll_source_type::ScrollSourceType,
    ) -> Option<NativeCompositorScrollUpdate> {
        self.UpdateCompositorPosition(pass, expected, position)
    }
    /// ScrollMarkerPseudoElement::ScrollIntoView (scroll_marker_pseudo_element.cc:166-217).
    /// Expose the selected marker inside its own group without moving ancestor scrollers.
    fn ScrollSelectedScrollMarkerIntoView(
        &self,
        pass: LayoutWrite<'_>,
        group_id: u64,
        marker_id: u64,
        apply_snap_alignment: bool,
    ) -> Option<NativeScrollResult> {
        let pass = pass.Read();
        pass.WithLayoutTables(|| {
            let tree = pass.Tree()?;
            let group_object = tree.GetLayoutObjectForNode(group_id)?;
            let group_box = unsafe { DynamicTo::<LayoutBox>(group_object).as_ref() }?;
            if group_box.GetScrollableArea().is_null() {
                return None;
            }
            let marker_object = tree.GetLayoutObjectForNode(marker_id)?;
            let rect = marker_object.AbsoluteBoundingBoxRectHandlingEmptyInlineDefault();
            let marker_style = marker_object.StyleRef();
            let margin = marker_style.ScrollMarginStrut();
            let params =
                self.markers
                    .SelectedMarkerParams(group_box, marker_object, apply_snap_alignment);
            Some(group_box.ScrollIntoOwnArea(rect, margin, params))
        })
    }
    fn TakeNativeScrollbarActivities(&self, pass: LayoutWrite<'_>) -> Vec<NativeScrollbarActivity> {
        pass.TakeScrollbarActivities()
    }
    fn PageScaleGeometry(&self, pass: LayoutRead<'_>) -> Option<NativePageScaleGeometry> {
        pass.WithLayoutTables(|| {
            let root = pass.Tree()?.Root();
            let view = unsafe { DynamicTo::<LayoutView>(root as *const _).as_ref() }?;
            let box_ = unsafe { DynamicTo::<LayoutBox>(root as *const _).as_ref() }?;
            let area = unsafe { box_.GetScrollableArea().as_ref() }?;
            let visible = area.VisibleContentRect(IncludeScrollbarsInRect::kExcludeScrollbars);
            Some(NativePageScaleGeometry {
                document_size: gfx::ToEnclosingRect(gfx::RectF::from(view.DocumentRect())).size(),
                layout_viewport_size: visible.size(),
                layout_scroll_offset: area.GetScrollOffset(),
                minimum_scroll_offset: area.MinimumScrollOffsetInt(),
                maximum_scroll_offset: area.MaximumScrollOffsetInt(),
            })
        })
    }
    fn LayoutViewportLogicalScrollArea(
        &self,
        pass: LayoutRead<'_>,
    ) -> Option<NativeLogicalScrollArea> {
        pass.WithLayoutTables(|| {
            let root = pass.Tree()?.Root();
            let box_ = unsafe { DynamicTo::<LayoutBox>(root).as_ref() }?;
            NativeLogicalScrollArea::ForBox(box_)
        })
    }
    fn WheelScrollableAreaTraversal(
        &self,
        pass: LayoutRead<'_>,
        target_node_id: u64,
    ) -> NativeWheelScrollableAreaTraversal {
        // core/scroll/scrollable_area.cc:1526-1536.
        pass.WithLayoutTables(|| {
            pass.Tree()
                .and_then(|tree| tree.OutputNode(target_node_id))
                .map_or_else(
                    NativeWheelScrollableAreaTraversal::Empty,
                    NativeWheelScrollableAreaTraversal::ForObject,
                )
        })
    }
    fn CompositorScrollArea(
        &self,
        pass: LayoutRead<'_>,
        expected: CompositorElementId,
    ) -> Option<NativeCompositorScrollArea> {
        pass.WithLayoutTables(|| self.AreaGeometry(pass, expected))
    }
    fn CompositorScrollbarOwner(
        &self,
        pass: LayoutRead<'_>,
        expected: CompositorElementId,
    ) -> Option<u64> {
        pass.WithLayoutTables(|| self.ScrollbarOwner(pass, expected))
    }
    fn BlockZoomBoundsForNode(&self, pass: LayoutRead<'_>, node: u64) -> Option<(bool, gfx::Rect)> {
        pass.WithLayoutTables(|| {
            let object = pass.Tree()?.OutputNode(node)?;
            Some((object.IsInline(), object.AbsoluteBoundingBoxRectDefault()))
        })
    }
}
