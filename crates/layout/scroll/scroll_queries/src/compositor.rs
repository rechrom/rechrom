use crate::LayoutScrollEngine;
use foundation::{CompositorElementId, DynamicTo, Persistent};
use layout_base::{
    engine::scroll::scroll_source::{NativeCompositorScrollArea, NativeCompositorScrollUpdate},
    internal::{
        layout_input::Offset, layout_scrollable_area::PaintLayerScrollableArea,
        layout_view::LayoutView, scrollbar_orientation::ScrollbarOrientation,
    },
    layout_engine::{LayoutRead, LayoutWrite},
};

impl LayoutScrollEngine {
    /// Resolve through LocalFrameView's creation/disposal registry. The
    /// document element names the root scroller but LayoutView owns its area.
    fn FindArea(
        &self,
        pass: LayoutRead<'_>,
        matches: impl Fn(&PaintLayerScrollableArea) -> bool,
    ) -> Option<Persistent<PaintLayerScrollableArea>> {
        let view = unsafe { DynamicTo::<LayoutView>(pass.Tree()?.Root()).as_ref() }?;
        view.RegisteredScrollableAreas().into_iter().find(|owner| {
            unsafe { owner.Get().as_ref() }
                .is_some_and(|area| !area.HasBeenDisposed() && matches(area))
        })
    }
    /// Resolve Blink's composited scrollbar element id back to the resident
    /// ScrollableArea owner for the non-composited fallback path.
    pub(crate) fn ScrollbarOwner(
        &self,
        pass: LayoutRead<'_>,
        expected: CompositorElementId,
    ) -> Option<u64> {
        let handle = self.FindArea(pass, |area| {
            (area.HasHorizontalScrollbar()
                && area.GetScrollbarElementId(ScrollbarOrientation::kHorizontalScrollbar)
                    == expected)
                || (area.HasVerticalScrollbar()
                    && area.GetScrollbarElementId(ScrollbarOrientation::kVerticalScrollbar)
                        == expected)
        })?;
        let area = unsafe { handle.Get().as_ref() }?;
        let owner = unsafe { area.GetLayoutBox().as_ref() }?;
        // The LayoutView's scrollbars belong to the viewport
        // scroller, which the Page names by the document element.
        if owner.IsLayoutView() {
            return owner.ScrollerNodeHandle().map(|node| node.Id());
        }
        owner.NearestDOMNodeId()
    }

    fn WithCompositorArea<T>(
        &self,
        pass: LayoutRead<'_>,
        expected: CompositorElementId,
        read: impl FnOnce(&PaintLayerScrollableArea, u64) -> T,
    ) -> Option<T> {
        let handle = self.FindArea(pass, |area| area.GetScrollElementId() == expected)?;
        let area = unsafe { handle.Get().as_ref() }?;
        let node = unsafe { area.GetLayoutBox().as_ref() }?.ScrollerNodeHandle()?;
        Some(read(area, node.Id()))
    }
    pub(crate) fn AreaGeometry(
        &self,
        pass: LayoutRead<'_>,
        expected: CompositorElementId,
    ) -> Option<NativeCompositorScrollArea> {
        self.WithCompositorArea(pass, expected, |area, target_node_id| {
            let minimum = area.MinimumScrollOffset();
            let maximum = area.MaximumScrollOffset();
            NativeCompositorScrollArea {
                target_node_id,
                minimum: Offset {
                    x: f64::from(minimum.x()),
                    y: f64::from(minimum.y()),
                },
                maximum: Offset {
                    x: f64::from(maximum.x()),
                    y: f64::from(maximum.y()),
                },
            }
        })
    }
    /// ScrollingCoordinator::DidCompositorScroll and
    /// ScrollableArea::DidCompositorScroll. The resident native area, the
    /// offset's only owner, commits it; the returned values (the node and its
    /// offsets before and after) let the embedding enqueue the scroll event
    /// and the paint update without exporting the area itself.
    pub(crate) fn UpdateCompositorPosition(
        &self,
        pass: LayoutWrite<'_>,
        expected: CompositorElementId,
        position: Offset,
    ) -> Option<NativeCompositorScrollUpdate> {
        let read = pass.Read();
        let (target_node_id, before, offset) = read.WithLayoutTables(|| {
            self.WithCompositorArea(read, expected, |area, target_node_id| {
                let position = gfx::PointF::new(position.x as f32, position.y as f32);
                (
                    target_node_id,
                    area.GetScrollOffset(),
                    area.ClampScrollOffset(&area.ScrollPositionToOffset(&position)),
                )
            })
        })?;
        let before = Offset {
            x: f64::from(before.x()),
            y: f64::from(before.y()),
        };
        let offset = Offset {
            x: f64::from(offset.x()),
            y: f64::from(offset.y()),
        };
        pass.CommitScrollOffset(
            target_node_id,
            offset,
            layout_style::style::scroll_enums::mojom::blink::ScrollType::kCompositor,
        )?;
        Some(NativeCompositorScrollUpdate {
            target_node_id,
            before,
            offset,
        })
    }
}
