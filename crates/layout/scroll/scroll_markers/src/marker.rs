use layout_base::{
    engine::scroll::scroll_source::{
        NativeScrollMarkerScroller, ResolveToPhysicalAlignment, ScrollAlignment,
        ScrollIntoViewParams, ScrollLogicalPosition,
    },
    internal::{
        layout_box::LayoutBox, layout_input::Offset, layout_object::LayoutObject,
        scroll_types::IncludeScrollbarsInRect,
    },
    layout_engine::IScrollMarkerEngine,
};
use layout_style::style::scroll_snap_data::cc::{SnapAlignment, SnapAxis};

pub struct ScrollMarkerEngine;
impl IScrollMarkerEngine for ScrollMarkerEngine {
    /// `node->GetLayoutObject() && node->GetLayoutObject()->IsScrollContainer()`
    /// (NearestScrollContainer / ChooseMarkerRecursively,
    /// scroll_marker_group_data.cc:520-529,566-568). The Document's object is
    /// the LayoutView.
    fn IsScrollContainer(&self, object: &LayoutObject) -> bool {
        object.IsScrollContainer()
    }
    /// The ScrollMarkerChooser inputs of `node_id`'s ScrollableArea
    /// (scroller->GetLayoutBox()->GetScrollableArea(),
    /// scroll_marker_group_data.cc:599-607); the document element and the
    /// Document reach the LayoutView's area.
    fn Scroller(&self, box_: &LayoutBox) -> Option<NativeScrollMarkerScroller> {
        let area = unsafe { box_.GetScrollableArea().as_ref() }?;
        let minimum = area.MinimumScrollOffset();
        let maximum = area.MaximumScrollOffset();
        let visible = area.VisibleContentRect(IncludeScrollbarsInRect::kExcludeScrollbars);
        // ScrollableArea::GetScrollOffsetForScrollMarkerUpdate
        // (scrollable_area.cc:1475-1484) prefers a running user or
        // programmatic scroll animation's target. Rechrom's smooth scrolls
        // animate on the compositor and commit each step through
        // DidCompositorScroll, so the main thread's area holds no running
        // animator: the current offset is the one to choose at.
        let offset = area.GetScrollOffset();
        Some(NativeScrollMarkerScroller {
            horizontal_writing_mode: box_.StyleRef().IsHorizontalWritingMode(),
            minimum: Offset {
                x: f64::from(minimum.x()),
                y: f64::from(minimum.y()),
            },
            maximum: Offset {
                x: f64::from(maximum.x()),
                y: f64::from(maximum.y()),
            },
            visible_width: f64::from(visible.width()),
            visible_height: f64::from(visible.height()),
            offset: Offset {
                x: f64::from(offset.x()),
                y: f64::from(offset.y()),
            },
        })
    }
    /// GetAlignmentForScrollTarget (scroll_marker_group_data.cc:36-56): the
    /// target's scroll-snap-align (none taken as start), through
    /// SnapAlignmentToV8ScrollLogicalPosition and ResolveToPhysicalAlignment.

    fn TargetAlignment(&self, target: &LayoutObject) -> (ScrollAlignment, ScrollAlignment) {
        let style = target.StyleRef();
        (
            Alignment(style, true, ScrollLogicalPosition::Start),
            Alignment(style, false, ScrollLogicalPosition::Start),
        )
    }
    fn SelectedMarkerParams(
        &self,
        group_box: &LayoutBox,
        marker_object: &LayoutObject,
        apply_snap_alignment: bool,
    ) -> ScrollIntoViewParams {
        let marker_style = marker_object.StyleRef();
        let mut align_x = ScrollAlignment::ToEdgeIfNeeded();
        let mut align_y = ScrollAlignment::ToEdgeIfNeeded();
        let group_style = group_box.StyleRef();
        let group_snap_type = *group_style.GetScrollSnapType();
        if apply_snap_alignment && !group_snap_type.is_none {
            let marker_snap_align = marker_style.GetScrollSnapAlign();
            let horizontal = group_style.IsHorizontalWritingMode();
            // ShouldSnapToAreaHorizontally / ShouldSnapToAreaVertically
            // (scroll_marker_pseudo_element.cc:34-56): both read the area's
            // inline alignment.
            let area_snaps = marker_snap_align.alignment_inline != SnapAlignment::kNone;
            let snaps_x = area_snaps
                && match group_snap_type.axis {
                    SnapAxis::kBoth | SnapAxis::kX => true,
                    SnapAxis::kInline => horizontal,
                    SnapAxis::kBlock => !horizontal,
                    _ => false,
                };
            let snaps_y = area_snaps
                && match group_snap_type.axis {
                    SnapAxis::kBoth | SnapAxis::kY => true,
                    SnapAxis::kBlock => horizontal,
                    SnapAxis::kInline => !horizontal,
                    _ => false,
                };
            // scroll_into_view_util::PhysicalAlignmentFromSnapAlignStyle
            // (scroll_into_view_util.cc:908-916): the marker's own
            // scroll-snap-align through SnapAlignmentToV8ScrollLogicalPosition
            // (none is nearest) and ResolveToPhysicalAlignment.
            if snaps_x {
                align_x = Alignment(marker_style, true, ScrollLogicalPosition::Nearest);
            }
            if snaps_y {
                align_y = Alignment(marker_style, false, ScrollLogicalPosition::Nearest);
            }
        }
        ScrollIntoViewParams {
            align_x,
            align_y,
            behavior: group_style.GetScrollBehavior(),
            // is_for_scroll_sequence = true so the requested behavior is used
            // (scroll_marker_pseudo_element.cc:207-213).
            is_for_scroll_sequence: true,
            ..ScrollIntoViewParams::default()
        }
    }
}

fn Alignment(
    style: &layout_style::style::computed_style::ComputedStyle,
    horizontal_axis: bool,
    none: ScrollLogicalPosition,
) -> ScrollAlignment {
    let snap = style.GetScrollSnapAlign();
    let position = |alignment: SnapAlignment| match alignment {
        SnapAlignment::kNone => none,
        SnapAlignment::kStart => ScrollLogicalPosition::Start,
        SnapAlignment::kEnd => ScrollLogicalPosition::End,
        SnapAlignment::kCenter => ScrollLogicalPosition::Center,
    };
    let writing = style.GetWritingDirection();
    ResolveToPhysicalAlignment(
        position(snap.alignment_inline),
        position(snap.alignment_block),
        horizontal_axis,
        style.IsHorizontalWritingMode(),
        [
            writing.InlineStart(),
            writing.InlineEnd(),
            writing.BlockStart(),
            writing.BlockEnd(),
        ],
    )
}
