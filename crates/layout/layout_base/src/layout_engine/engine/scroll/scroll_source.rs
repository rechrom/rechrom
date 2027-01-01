//! Borrowed source owner for focus and autoscroll. This port retains the live
//! LayoutObject identity and returns ordinary node/offset mutations.
use crate::internal::layout_box::LayoutBox;
pub use crate::internal::layout_box::{
    NativeScrollBubble, NativeScrollOffset, NativeScrollResult, ScrollAlignment,
    ScrollAlignmentBehavior, ScrollIntoViewParams,
};
use crate::internal::layout_input::Offset;
use crate::internal::layout_object::LayoutObject;
use crate::internal::layout_pass_scope::LayoutPassScope;
pub use crate::internal::layout_scrollable_area::{
    NativeLayoutSnapPlan, NativePageScrollCommand, NativePageScrollRequest,
    NativePendingSnapTarget, NativeSnapAnimationState, NativeSnapTargetNotification,
};
use crate::layout_engine::{LayoutEngine, LayoutRect};
use foundation::{ LayoutUnit, PhysicalOffset, PhysicalRect, PhysicalSize};

/// Call-scoped facts from LocalFrameView's retained ScrollableArea registry.
/// The native area itself never crosses the LayoutNG package boundary.
#[derive(Clone, Copy, Debug)]
pub struct NativeCompositorScrollArea {
    pub target_node_id: u64,
    pub minimum: Offset,
    pub maximum: Offset,
}

#[derive(Clone, Copy, Debug)]
pub struct NativeCompositorScrollUpdate {
    pub target_node_id: u64,
    /// The area's offset before this update.
    pub before: Offset,
    pub offset: Offset,
}

/// The translation between document absolute space and the local root-frame
/// space. Supplied by the frame embedding; this value never links two Pages.
#[derive(Clone, Copy, Debug, Default)]
pub struct NativeScrollFrameGeometry {
    pub document_to_root_frame: Offset,
}

/// V8ScrollLogicalPosition (core/frame/scroll_into_view_options.idl).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollLogicalPosition {
    Start,
    Center,
    End,
    Nearest,
    Auto,
}

/// ScrollIntoViewOptions (scroll_into_view_options.idl: block, inline and
/// ScrollOptions' behavior) after the IDL conversion.
#[derive(Clone, Copy, Debug)]
pub struct ScrollIntoViewOptions {
    pub block: ScrollLogicalPosition,
    pub inline_position: ScrollLogicalPosition,
    pub behavior: layout_style::style::scroll_enums::mojom::blink::ScrollBehavior,
}

/// scroll_into_view_util::ResolveToPhysicalAlignment
/// (scroll_into_view_util.cc:693-747) for the horizontal axis
/// (`horizontal_axis`) or the vertical one. `directions` are the style's
/// WritingDirection InlineStart, InlineEnd, BlockStart and BlockEnd, which
/// PhysicalToLogical maps onto TopAlways / RightAlways / BottomAlways /
/// LeftAlways.
fn ResolveToPhysicalAlignment(
    inline_alignment: ScrollLogicalPosition,
    block_alignment: ScrollLogicalPosition,
    horizontal_axis: bool,
    is_horizontal_writing_mode: bool,
    directions: [foundation::PhysicalDirection; 4],
) -> ScrollAlignment {
    let alignment = if horizontal_axis == is_horizontal_writing_mode {
        inline_alignment
    } else {
        block_alignment
    };
    let physical = |direction: foundation::PhysicalDirection| match direction {
        foundation::PhysicalDirection::kUp => ScrollAlignment::TopAlways(),
        foundation::PhysicalDirection::kRight => ScrollAlignment::RightAlways(),
        foundation::PhysicalDirection::kDown => ScrollAlignment::BottomAlways(),
        foundation::PhysicalDirection::kLeft => ScrollAlignment::LeftAlways(),
    };
    let [inline_start, inline_end, block_start, block_end] = directions;
    match alignment {
        ScrollLogicalPosition::Center => ScrollAlignment::CenterAlways(),
        ScrollLogicalPosition::Nearest => ScrollAlignment::ToEdgeIfNeeded(),
        ScrollLogicalPosition::Start => physical(if horizontal_axis == is_horizontal_writing_mode {
            inline_start
        } else {
            block_start
        }),
        ScrollLogicalPosition::End => physical(if horizontal_axis == is_horizontal_writing_mode {
            inline_end
        } else {
            block_end
        }),
        // Default values (scroll_into_view_util.cc:738-746).
        ScrollLogicalPosition::Auto => match (is_horizontal_writing_mode, horizontal_axis) {
            (true, true) => ScrollAlignment::ToEdgeIfNeeded(),
            (true, false) => ScrollAlignment::TopAlways(),
            (false, true) => ScrollAlignment::LeftAlways(),
            (false, false) => ScrollAlignment::ToEdgeIfNeeded(),
        },
    }
}

/// ScrollTimeline::ComputeTimelineState (scroll_timeline.cc:95-166).
/// Layout owns the physical axis, scroll origin and current scroll offset.
#[derive(Clone, Copy, Debug)]
pub struct NativeScrollTimelineOffsets {
    pub current: f64,
    pub extent: f64,
    pub view: Option<NativeViewTimelineOffsets>,
}

/// ViewTimeline::CalculateOffsets (view_timeline.cc:303-378).
#[derive(Clone, Copy, Debug)]
pub struct NativeViewTimelineOffsets {
    pub start: f64,
    pub end: f64,
    pub entry_crossing_distance: f64,
    pub exit_crossing_distance: f64,
}

/// The ScrollableArea facts one ScrollMarkerChooser reads
/// (scroll_marker_group_data.h:28-46): the scroll range, the visible size
/// (VisibleWidth / VisibleHeight) and the scroll offset the marker update
/// chooses at (ScrollableArea::GetScrollOffsetForScrollMarkerUpdate), plus
/// the scroller box's writing mode that picks the primary axis
/// (ScrollMarkerGroupData::ChooseMarker, scroll_marker_group_data.cc:455-458).
#[derive(Clone, Copy, Debug)]
pub struct NativeScrollMarkerScroller {
    pub horizontal_writing_mode: bool,
    pub minimum: Offset,
    pub maximum: Offset,
    pub visible_width: f64,
    pub visible_height: f64,
    pub offset: Offset,
}

/// GetAlignmentForScrollTarget (scroll_marker_group_data.cc:36-56): the
/// target's scroll-snap-align (none taken as start), through
/// SnapAlignmentToV8ScrollLogicalPosition and ResolveToPhysicalAlignment.
fn ScrollMarkerTargetAlignment(
    style: &layout_style::style::computed_style::ComputedStyle,
    horizontal_axis: bool,
) -> ScrollAlignment {
    use layout_style::style::scroll_snap_data::cc::SnapAlignment;
    let snap = style.GetScrollSnapAlign();
    let position = |alignment: SnapAlignment| match alignment {
        SnapAlignment::kNone | SnapAlignment::kStart => ScrollLogicalPosition::Start,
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

impl LayoutEngine {
    /// `node->GetLayoutObject() && node->GetLayoutObject()->IsScrollContainer()`
    /// (NearestScrollContainer / ChooseMarkerRecursively,
    /// scroll_marker_group_data.cc:520-529,566-568). The Document's object is
    /// the LayoutView.
    pub fn IsScrollContainerForNode(&self, node_id: u64) -> bool {
        let Some(tree) = self.GetLayoutTree() else {
            return false;
        };
        let _scope = self.NativeScrollPassScope();
        tree.GetLayoutObjectForNode(node_id)
            .is_some_and(|object| object.IsScrollContainer())
    }

    /// cpp: css_animations.cc:933-953, scroll_timeline.cc:206-269,389-415,
    /// scroll_snapshot_timeline.cc:167-181,297-306. For nearest, resolve the
    /// logical axis with the any-axis ancestor's writing mode first, then
    /// select the ancestor scrolling that physical axis.
    pub fn ScrollTimelineOffsets(
        &self,
        node_id: u64,
        scroller: style_values::TimelineScroller,
        axis: style_values::TimelineAxis,
        view_inset: Option<&style_values::TimelineInset>,
    ) -> Option<NativeScrollTimelineOffsets> {
        use layout_geometry::geometry::axis::{
            kPhysicalAxesHorizontal, kPhysicalAxesNone, kPhysicalAxesVertical, PhysicalAxis,
        };
        use style_values::{TimelineAxis, TimelineScroller};
        let tree = self.GetLayoutTree()?;
        let _scope = self.NativeScrollPassScope();
        let view = unsafe { foundation::DynamicTo::<LayoutBox>(tree.Root()).as_ref() }?;
        let (reference, nearest) = match scroller {
            TimelineScroller::kRoot => (view, None),
            TimelineScroller::kSelf => {
                let object = tree.GetScrollerObjectForNode(node_id)?;
                let source = unsafe { foundation::DynamicTo::<LayoutBox>(object).as_ref() }?;
                (source, None)
            }
            TimelineScroller::kNearest => {
                let object = tree.GetLayoutObjectForNode(node_id)?;
                let source = unsafe { object.ContainingScrollContainerAnyAxisDefault().as_ref() };
                (source.unwrap_or(view), Some(object))
            }
        };
        let horizontal = match axis {
            TimelineAxis::kBlock => !reference.StyleRef().IsHorizontalWritingMode(),
            TimelineAxis::kInline => reference.StyleRef().IsHorizontalWritingMode(),
            TimelineAxis::kX => true,
            TimelineAxis::kY => false,
        };
        let (physical_axis, axes) = if horizontal {
            (PhysicalAxis::kHorizontal, kPhysicalAxesHorizontal)
        } else {
            (PhysicalAxis::kVertical, kPhysicalAxesVertical)
        };
        let source = if let Some(object) = nearest {
            unsafe { object.ContainingScrollContainer(physical_axis).as_ref() }.unwrap_or(view)
        } else {
            reference
        };
        let area = unsafe { source.GetScrollableArea().as_ref() }?;
        if area.ScrollableAxes() & axes == kPhysicalAxesNone {
            return None;
        }
        let minimum = area.MinimumScrollOffset();
        let maximum = area.MaximumScrollOffset();
        let current = area.GetScrollOffset();
        let (current, extent) = if horizontal {
            (current.x(), maximum.x() - minimum.x())
        } else {
            (current.y(), maximum.y() - minimum.y())
        };
        Some(NativeScrollTimelineOffsets {
            current: f64::from(current.abs()),
            extent: f64::from(extent),
            view: if let Some(inset) = view_inset {
                Some(super::view_timeline::CalculateOffsets(
                    nearest?, source, area, physical_axis, inset,
                )?)
            } else {
                None
            },
        })
    }

    /// The ScrollMarkerChooser inputs of `node_id`'s ScrollableArea
    /// (scroller->GetLayoutBox()->GetScrollableArea(),
    /// scroll_marker_group_data.cc:599-607); the document element and the
    /// Document reach the LayoutView's area.
    pub fn ScrollMarkerScroller(&self, node_id: u64) -> Option<NativeScrollMarkerScroller> {
        let tree = self.GetLayoutTree()?;
        let _scope = self.NativeScrollPassScope();
        let object = tree.GetScrollerObjectForNode(node_id)?;
        let box_ = unsafe {
            foundation::DynamicTo::<LayoutBox>(object as *const LayoutObject).as_ref()
        }?;
        let area = unsafe { box_.GetScrollableArea().as_ref() }?;
        let minimum = area.MinimumScrollOffset();
        let maximum = area.MaximumScrollOffset();
        let visible = area.VisibleContentRect(
            crate::internal::scroll_types::IncludeScrollbarsInRect::kExcludeScrollbars,
        );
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

    /// ScrollMarkerChooser::GetScrollTargetPosition (scroll_marker_group_data.
    /// cc:83-125) along both axes: the scroll offset of `scroller_id`'s area
    /// that exposes `target_id`'s AbsoluteBoundingBoxRectForScrollIntoView,
    /// expanded by its scroll-margin, aligned by its scroll-snap-align. For a
    /// ::scroll-marker the bounding box object is the marker's LayoutObject,
    /// whose AbsoluteBoundingBoxRectForScrollIntoView is its originating
    /// element's box (layout_object.cc), so the caller names the originating
    /// element. None when either has no box or the scroller no area.
    pub fn ScrollMarkerTargetOffset(&self, scroller_id: u64, target_id: u64) -> Option<Offset> {
        let tree = self.GetLayoutTree()?;
        let _scope = self.NativeScrollPassScope();
        let scroller = tree.GetScrollerObjectForNode(scroller_id)?;
        let scroller_box = unsafe {
            foundation::DynamicTo::<LayoutBox>(scroller as *const LayoutObject).as_ref()
        }?;
        let target = tree.GetLayoutObjectForNode(target_id)?;
        let style = target.StyleRef();
        let margin = style.ScrollMarginStrut();
        let rect = target.AbsoluteBoundingBoxRectForScrollIntoView();
        let offset = scroller_box.ScrollOffsetToExpose(
            rect,
            margin,
            ScrollMarkerTargetAlignment(style, true),
            ScrollMarkerTargetAlignment(style, false),
        )?;
        Some(Offset {
            x: f64::from(offset.x()),
            y: f64::from(offset.y()),
        })
    }

    /// ScrollMarkerPseudoElement::ScrollIntoView (scroll_marker_pseudo_
    /// element.cc:166-217), run by LocalFrameView::
    /// ExecutePendingScrollMarkerSelectionUpdates for a group whose selected
    /// marker changed: the ::scroll-marker `marker_id`'s own box
    /// (AbsoluteBoundingBoxRectHandlingEmptyInline, expanded by its
    /// scroll-margin) is brought into view in the ScrollableArea of the
    /// ::scroll-marker-group box `group_id` alone, at the nearest edge, or at
    /// the marker's scroll-snap-align when `apply_snap_alignment` and the
    /// group is a snap container on that axis; with the group's
    /// scroll-behavior. None when either has no box or the group box does
    /// not scroll.
    pub fn ScrollSelectedScrollMarkerIntoView(
        &mut self,
        group_id: u64,
        marker_id: u64,
        apply_snap_alignment: bool,
    ) -> Option<NativeScrollResult> {
        use layout_style::style::scroll_snap_data::cc::{SnapAlignment, SnapAxis};
        let tree = self.GetLayoutTree()?;
        let _scope = self.NativeScrollPassScope();
        let group_object = tree.GetLayoutObjectForNode(group_id)?;
        let group_box = unsafe {
            foundation::DynamicTo::<LayoutBox>(group_object as *const LayoutObject).as_ref()
        }?;
        if group_box.GetScrollableArea().is_null() {
            return None;
        }
        let marker_object = tree.GetLayoutObjectForNode(marker_id)?;
        let rect = marker_object.AbsoluteBoundingBoxRectHandlingEmptyInlineDefault();
        let marker_style = marker_object.StyleRef();
        let margin = marker_style.ScrollMarginStrut();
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
            let position = |alignment: SnapAlignment| match alignment {
                SnapAlignment::kNone => ScrollLogicalPosition::Nearest,
                SnapAlignment::kStart => ScrollLogicalPosition::Start,
                SnapAlignment::kEnd => ScrollLogicalPosition::End,
                SnapAlignment::kCenter => ScrollLogicalPosition::Center,
            };
            let writing = marker_style.GetWritingDirection();
            let directions = [
                writing.InlineStart(),
                writing.InlineEnd(),
                writing.BlockStart(),
                writing.BlockEnd(),
            ];
            let physical = |horizontal_axis: bool| {
                ResolveToPhysicalAlignment(
                    position(marker_snap_align.alignment_inline),
                    position(marker_snap_align.alignment_block),
                    horizontal_axis,
                    marker_style.IsHorizontalWritingMode(),
                    directions,
                )
            };
            if snaps_x {
                align_x = physical(true);
            }
            if snaps_y {
                align_y = physical(false);
            }
        }
        let params = ScrollIntoViewParams {
            align_x,
            align_y,
            behavior: group_style.GetScrollBehavior(),
            // is_for_scroll_sequence = true so the requested behavior is used
            // (scroll_marker_pseudo_element.cc:207-213).
            is_for_scroll_sequence: true,
            ..ScrollIntoViewParams::default()
        };
        Some(group_box.ScrollIntoOwnArea(rect, margin, params))
    }
}

pub struct NativeScrollSource<'a> {
    // Holding this borrow prevents tree retirement while the native identity
    // below is in use. No pointer leaves the port.
    _scope: LayoutPassScope,
    _engine: &'a mut LayoutEngine,
    object: *mut LayoutObject,
    frame: NativeScrollFrameGeometry,
}
fn Physical(offset: Offset) -> PhysicalOffset {
    PhysicalOffset::new(
        LayoutUnit::from_f64(offset.x),
        LayoutUnit::from_f64(offset.y),
    )
}
fn OffsetFromPhysical(offset: PhysicalOffset) -> Offset {
    Offset {
        x: offset.left.ToDouble(),
        y: offset.top.ToDouble(),
    }
}
impl LayoutEngine {
    /// Resolve Blink's composited scrollbar element id back to the resident
    /// ScrollableArea owner for the non-composited fallback path.
    pub fn CompositorScrollbarOwner(
        &self,
        expected: foundation::CompositorElementId,
    ) -> Option<u64> {
        use crate::internal::scrollbar_orientation::ScrollbarOrientation;
        let tree = self.GetLayoutTree()?;
        let _scope = self.NativeScrollPassScope();
        let view = unsafe {
            foundation::DynamicTo::<crate::internal::layout_view::LayoutView>(
                tree.Root() as *const LayoutObject,
            )
            .as_ref()
        }?;
        for owner in view.RegisteredScrollableAreas() {
            let Some(area) = (unsafe { owner.Get().as_ref() }) else {
                continue;
            };
            if area.HasBeenDisposed() {
                continue;
            }
            let matches = (area.HasHorizontalScrollbar()
                && area.GetScrollbarElementId(ScrollbarOrientation::kHorizontalScrollbar)
                    == expected)
                || (area.HasVerticalScrollbar()
                    && area.GetScrollbarElementId(ScrollbarOrientation::kVerticalScrollbar)
                        == expected);
            if matches {
                let owner = unsafe { &*area.GetLayoutBox() };
                // The LayoutView's scrollbars belong to the viewport
                // scroller, which the Page names by the document element.
                if owner.IsLayoutView() {
                    return owner.ScrollerNodeHandle().map(dom_node::Node::Id);
                }
                return owner.NearestDOMNodeId();
            }
        }
        None
    }

    /// LocalFrameView::ScrollableAreaWithElementId, local_frame_view.cc:4279-4289.
    ///
    /// The compositor element id names the resident PaintLayerScrollableArea,
    /// not necessarily the LayoutObject returned for its DOM node. In
    /// particular, the document element is the DOM-visible root scroller while
    /// LayoutView owns the native area. Resolve that original identity through
    /// LayoutView's creation/disposal registry instead of reconstructing it
    /// from exported Paint property nodes.
    pub fn CompositorScrollArea(
        &self,
        expected: foundation::CompositorElementId,
    ) -> Option<NativeCompositorScrollArea> {
        let tree = self.GetLayoutTree()?;
        let _scope = self.NativeScrollPassScope();
        let view = unsafe {
            foundation::DynamicTo::<crate::internal::layout_view::LayoutView>(
                tree.Root() as *const LayoutObject,
            )
            .as_ref()
        }?;
        let area = view.RegisteredScrollableAreas().into_iter().find(|area| {
            let pointer = area.Get();
            !pointer.is_null()
                && !unsafe { &*pointer }.HasBeenDisposed()
                && unsafe { &*pointer }.GetScrollElementId() == expected
        })?;
        let area = unsafe { &*area.Get() };
        let box_ = unsafe { area.GetLayoutBox().as_ref() }?;
        // The LayoutView's area is named by the document element.
        let node = box_.ScrollerNodeHandle()?;
        let minimum = area.MinimumScrollOffset();
        let maximum = area.MaximumScrollOffset();
        Some(NativeCompositorScrollArea {
            target_node_id: node.Id(),
            minimum: Offset {
                x: f64::from(minimum.x()),
                y: f64::from(minimum.y()),
            },
            maximum: Offset {
                x: f64::from(maximum.x()),
                y: f64::from(maximum.y()),
            },
        })
    }


    /// ScrollingCoordinator::DidCompositorScroll and
    /// ScrollableArea::DidCompositorScroll. The resident native area, the
    /// offset's only owner, commits it; the returned values (the node and its
    /// offsets before and after) let the embedding enqueue the scroll event
    /// and the paint update without exporting the area itself.
    pub fn DidCompositorScroll(
        &mut self,
        expected: foundation::CompositorElementId,
        position: Offset,
        _source_type: scroll_snap::scroll_source_type::ScrollSourceType,
    ) -> Option<NativeCompositorScrollUpdate> {
        let (target_node_id, before, offset) = {
            let tree = self.GetLayoutTree()?;
            let _scope = self.NativeScrollPassScope();
            let view = unsafe {
                foundation::DynamicTo::<crate::internal::layout_view::LayoutView>(
                    tree.Root() as *const LayoutObject,
                )
                .as_ref()
            }?;
            let area = view.RegisteredScrollableAreas().into_iter().find(|area| {
                let pointer = area.Get();
                !pointer.is_null()
                    && !unsafe { &*pointer }.HasBeenDisposed()
                    && unsafe { &*pointer }.GetScrollElementId() == expected
            })?;
            let area = unsafe { &*area.Get() };
            let box_ = unsafe { area.GetLayoutBox().as_ref() }?;
            // The LayoutView's area is named by the document element.
            let node = box_.ScrollerNodeHandle()?;
            let position = gfx::PointF::new(position.x as f32, position.y as f32);
            (
                node.Id(),
                area.GetScrollOffset(),
                area.ClampScrollOffset(&area.ScrollPositionToOffset(&position)),
            )
        };
        let before = Offset {
            x: f64::from(before.x()),
            y: f64::from(before.y()),
        };
        let offset = Offset {
            x: f64::from(offset.x()),
            y: f64::from(offset.y()),
        };
        // ScrollableArea::DidCompositorScroll mutates the one resident
        // PaintLayerScrollableArea (scrollable_area.cc).
        let changed = self.GetLayoutTreeMut()?.UpdateScrollOffset(
            target_node_id,
            offset,
            layout_style::style::scroll_enums::mojom::blink::ScrollType::kCompositor,
        )?;
        // SetNeedsPaintPropertyUpdate's lifecycle mark: the next scroll
        // lifecycle refreshes this scroller's paint properties on the
        // resident result (a scroll offset never invalidates layout).
        if changed {
            self.scrolled_ids_.insert(target_node_id);
        }
        Some(NativeCompositorScrollUpdate {
            target_node_id,
            before,
            offset,
        })
    }

    /// ScrollableArea::GetScrollOffset of the resident
    /// PaintLayerScrollableArea of `node_id`'s box, the offset's only owner;
    /// the document element's is the LayoutView's area (the page's main
    /// scroll offset). None when the node has no box with an area.
    pub fn ScrollOffsetForNode(&self, node_id: u64) -> Option<Offset> {
        let tree = self.GetLayoutTree()?;
        let _scope = self.NativeScrollPassScope();
        // The document element reaches the LayoutView's area.
        let object = tree.GetScrollerObjectForNode(node_id)?;
        let box_ = unsafe {
            foundation::DynamicTo::<LayoutBox>(object as *const LayoutObject).as_ref()
        }?;
        let area = unsafe { box_.GetScrollableArea().as_ref() }?;
        let offset = area.GetScrollOffset();
        Some(Offset {
            x: f64::from(offset.x()),
            y: f64::from(offset.y()),
        })
    }

    /// LocalFrameView::LayoutViewport()->VisibleContentRect(
    /// kExcludeScrollbars).size() (tree_scope.cc:234-236
    /// PointInFrameContentIfVisible): the LayoutView's
    /// PaintLayerScrollableArea, in physical pixels, as (width, height).
    pub fn LayoutViewportVisibleContentSize(&self) -> Option<(i32, i32)> {
        let tree = self.GetLayoutTree()?;
        let _scope = self.NativeScrollPassScope();
        let view = unsafe {
            foundation::DynamicTo::<crate::internal::layout_view::LayoutView>(
                tree.Root() as *const LayoutObject,
            )
            .as_ref()
        }?;
        let area = unsafe { view.GetScrollableArea().as_ref() }?;
        let rect = area.VisibleContentRect(
            crate::internal::scroll_types::IncludeScrollbarsInRect::kExcludeScrollbars,
        );
        Some((rect.width(), rect.height()))
    }

    /// ScrollableArea::SetScrollOffset (core/scroll/scrollable_area.cc) ->
    /// PaintLayerScrollableArea::UpdateScrollOffset
    /// (core/paint/paint_layer_scrollable_area.cc:427-453): the resident area
    /// of `node_id` takes the offset now, in place, so the caller's next
    /// read sees it; the paint-property update waits for the next lifecycle.
    /// Returns the area's offset before the update, or None when the node
    /// has no resident scrollable area (Chromium has nothing to scroll then).
    pub fn SetScrollOffset(
        &mut self,
        node_id: u64,
        offset: Offset,
        scroll_type: layout_style::style::scroll_enums::mojom::blink::ScrollType,
    ) -> Option<Offset> {
        // ScrollableArea::SetScrollOffset never takes a non-finite offset
        // (ScrollableArea::NormalizeNonFiniteScroll); the caller rejects it.
        if !offset.x.is_finite() || !offset.y.is_finite() {
            return None;
        }
        let before = self.ScrollOffsetForNode(node_id)?;
        let changed = self
            .GetLayoutTreeMut()?
            .UpdateScrollOffset(node_id, offset, scroll_type)?;
        // SetNeedsPaintPropertyUpdate's lifecycle mark (see
        // DidCompositorScroll); an unchanged offset marks nothing.
        if changed {
            self.scrolled_ids_.insert(node_id);
        }
        Some(before)
    }

    /// The EventHandler::ScheduleCursorUpdate requests this frame's
    /// LayoutObject::StyleWillChange made so far (layout_object.cc:
    /// 3417-3424): the count rises whenever an object's cursor changes.
    pub fn CursorStyleGeneration(&self) -> u64 {
        let Some(tree) = self.GetLayoutTree() else {
            return 0;
        };
        unsafe {
            foundation::DynamicTo::<crate::internal::layout_view::LayoutView>(
                tree.Root() as *const LayoutObject,
            )
            .as_ref()
        }
        .map_or(0, |view| view.CursorStyleGeneration())
    }

    /// LocalFrameView::EnqueueScrollEvents (core/frame/local_frame_view.cc):
    /// the scrollers whose offset a clamping or anchoring update changed
    /// since the last call, as their node ids, keeping only those whose
    /// offset still differs from its value before the first change.
    pub fn TakeScrollEventTargets(&self) -> Vec<u64> {
        let Some(tree) = self.GetLayoutTree() else {
            return Vec::new();
        };
        let _scope = self.NativeScrollPassScope();
        let Some(view) = (unsafe {
            foundation::DynamicTo::<crate::internal::layout_view::LayoutView>(
                tree.Root() as *const LayoutObject,
            )
            .as_ref()
        }) else {
            return Vec::new();
        };
        view.TakeScrollEventQueue()
            .into_iter()
            .filter_map(|(node_id, before)| {
                let object = tree.GetScrollerObjectForNode(node_id)?;
                let box_ = unsafe {
                    foundation::DynamicTo::<LayoutBox>(object as *const LayoutObject).as_ref()
                }?;
                let area = unsafe { box_.GetScrollableArea().as_ref() }?;
                (area.GetScrollOffset() != before).then_some(node_id)
            })
            .collect()
    }

    /// ScrollingCoordinator::UpdateCompositorScrollOffset
    /// (scrolling_coordinator.cc:103-112) for the areas whose offset
    /// PaintLayerScrollableArea::UpdateScrollOffset changed since the last
    /// call (paint_layer_scrollable_area.cc:478-482): each live area's scroll
    /// element id with its current ScrollableArea::ScrollPosition, the value
    /// PaintArtifactCompositor::DirectlySetScrollOffset writes into the main
    /// cc ScrollTree. An area disposed since it was queued is dropped.
    pub fn TakeCompositorScrollOffsetUpdates(
        &self,
    ) -> Vec<(foundation::CompositorElementId, Offset)> {
        let Some(tree) = self.GetLayoutTree() else {
            return Vec::new();
        };
        let _scope = self.NativeScrollPassScope();
        let Some(view) = (unsafe {
            foundation::DynamicTo::<crate::internal::layout_view::LayoutView>(
                tree.Root() as *const LayoutObject,
            )
            .as_ref()
        }) else {
            return Vec::new();
        };
        let queued = view.TakeCompositorScrollOffsetQueue();
        if queued.is_empty() {
            return Vec::new();
        }
        let areas = view.RegisteredScrollableAreas();
        queued
            .into_iter()
            .filter_map(|element| {
                let area = areas.iter().find_map(|area| {
                    let area = unsafe { area.Get().as_ref() }?;
                    (!area.HasBeenDisposed() && area.GetScrollElementId() == element)
                        .then_some(area)
                })?;
                let position = area.ScrollPosition();
                Some((
                    element,
                    Offset {
                        x: f64::from(position.x()),
                        y: f64::from(position.y()),
                    },
                ))
            })
            .collect()
    }

    /// SelectionEditor::SetSelectionAndEndTyping keeps the actual anonymous
    /// containing-block identity while comparing old/new text-overflow owners.
    /// The opaque value is call-scoped to the synchronous FrameSelection
    /// transaction; no LayoutObject pointer is retained by the caller.
    pub fn SelectionTextOverflowOwnerIdentity(&self, node_id: u64) -> Option<usize> {
        let _scope = self.NativeScrollPassScope();
        let object = self.GetLayoutTree()?.GetLayoutObjectForNode(node_id)?;
        let owner = object.ContainingBlockForTextOverflow();
        (!owner.is_null()).then_some(owner as usize)
    }

    /// Consume the call-scoped identity returned immediately above. The Page
    /// holds this engine for the entire synchronous transaction, so the native
    /// tree cannot retire the anonymous owner between lookup and mutation.
    pub fn SetContainsSelectionFocusByIdentity(
        &mut self,
        owner_identity: usize,
        contains_focus: bool,
    ) -> Option<u64> {
        let _scope = self.NativeScrollPassScope();
        let owner = owner_identity as *mut LayoutObject;
        assert!(!owner.is_null(), "selection text-overflow owner");
        let owner = unsafe { &mut *owner };
        if owner.StyleRef().TextOverflow().IsClip()
            || owner.ContainsSelectionFocus() == contains_focus
        {
            return None;
        }
        owner.SetContainsSelectionFocus(contains_focus);
        owner.DOMNodeHandle().map(dom_node::Node::Id)
    }

    /// SelectionEditor::InvalidateTextOverflowLayoutForNode,
    /// selection_editor.cc:196-212. This is invoked by Page only after the
    /// deferred internal-default task has begun; the synchronous selection
    /// transaction never dirties Layout during hit testing.
    pub fn InvalidateTextOverflowLayoutForNode(&mut self, node_id: u64) -> bool {
        let _scope = self.NativeScrollPassScope();
        let Some(owner) = self
            .GetLayoutTree()
            .and_then(|tree| tree.GetLayoutObjectForNode(node_id))
            .map(|owner| owner as *const LayoutObject as *mut LayoutObject)
        else {
            return false;
        };
        let reason = std::ptr::addr_of!(crate::internal::layout_invalidation_reason::kStyleChange);
        unsafe { &mut *owner }.SetNeedsLayout(reason);
        let mut child = unsafe { &*owner }.SlowFirstChild();
        while let Some(current) = unsafe { child.as_mut() } {
            let next = current.NextSibling();
            if current.IsLayoutBlock() {
                current.SetNeedsLayout(reason);
            }
            child = next;
        }
        true
    }

    pub fn BoundingBoxForScrollIntoView(&self, id: u64) -> PhysicalRect {
        let _scope = self.NativeScrollPassScope();
        self.GetLayoutTree()
            .and_then(|t| t.GetLayoutObjectForNode(id))
            .map_or_else(PhysicalRect::default, |o| {
                o.AbsoluteBoundingBoxRectForScrollIntoView()
            })
    }
    /// Source: Scrollbar::ConvertFromRootFrame after its FrameView conversion,
    /// scrollbar.cc:808-830; paint_layer_scrollable_area.cc:388-398.
    pub fn ScrollbarPointFromContainingFrame(
        &self,
        scrollbar: &crate::internal::scrollbar::Scrollbar,
        point: gfx::Point,
    ) -> gfx::Point {
        if self.GetLayoutTree().is_none() {
            return point;
        }
        let _scope = self.NativeScrollPassScope();
        scrollbar.ConvertContainingFramePointToScrollbar(point)
    }
    /// ScrollMut and ListBoxSelectType::ScrollToOptionTask must borrow the
    /// same service, including when the host omitted interactive scrolling.
    pub fn NativeScrollSource(&mut self, id: u64) -> Option<NativeScrollSource<'_>> {
        let (engine, pass) = self.ScrollEngineMut()?;
        engine.NativeScrollSource(pass, id)
    }
    pub(super) fn NativeScrollSourceInFrame(
        &mut self,
        id: u64,
        frame: NativeScrollFrameGeometry,
    ) -> Option<NativeScrollSource<'_>> {
        let object =
            self.GetLayoutTree()?.OutputNode(id)? as *const LayoutObject as *mut LayoutObject;
        let scope = self.NativeScrollPassScope();
        Some(NativeScrollSource {
            _scope: scope,
            _engine: self,
            object,
            frame,
        })
    }
}
impl NativeScrollSource<'_> {
    pub fn IsScrollContainerBox(&self) -> bool {
        let object = unsafe { &*self.object };
        object.IsBox() && unsafe { &*self.object.cast::<LayoutBox>() }.IsScrollContainer()
    }
    pub fn ScrollIntoOwnArea(
        &mut self,
        rect: PhysicalRect,
        margin: layout_geometry::geometry::box_strut::PhysicalBoxStrut,
        params: ScrollIntoViewParams,
    ) -> NativeScrollResult {
        assert!(unsafe { &*self.object }.IsBox());
        unsafe { &*self.object.cast::<LayoutBox>() }.ScrollIntoOwnArea(rect, margin, params)
    }
    fn Box(&self) -> Option<&LayoutBox> {
        unsafe { (&*self.object).EnclosingBox().as_ref() }
    }
    pub fn FindAutoscrollable(&self, middle_click: bool) -> Option<u64> {
        let box_ = LayoutBox::FindAutoscrollable(self.object, middle_click);
        unsafe { box_.as_ref()? }
            .DOMNodeHandle()
            .map(dom_node::Node::Id)
    }
    pub fn HasHorizontallyScrollableAncestor(&self) -> bool {
        LayoutBox::HasHorizontallyScrollableAncestor(self.object)
    }
    pub fn CalculateAutoscrollDirection(&self, point_in_root_frame: Offset) -> Offset {
        let Some(box_) = self.Box() else {
            return Offset::default();
        };
        OffsetFromPhysical(box_.CalculateAutoscrollDirectionInRootFrame(
            &gfx::PointF::new(point_in_root_frame.x as f32, point_in_root_frame.y as f32),
            Physical(self.frame.document_to_root_frame),
        ))
    }
    pub fn Autoscroll(&mut self, point_in_root_frame: Offset) -> NativeScrollResult {
        let Some(box_) = self.Box() else {
            return NativeScrollResult::default();
        };
        // LocalFrameView::ConvertFromRootFrame; host FrameView retains this
        // translation and Layout owns the scroll algorithm after conversion.
        let absolute = Physical(point_in_root_frame) - Physical(self.frame.document_to_root_frame);
        box_.AutoscrollWithResult(&absolute)
    }
    /// Element::UpdateSelectionOnFocus, element.cc:8741-8759; the default
    /// CreateScrollIntoViewParams aligns both axes CenterIfNeeded. Preserve
    /// partial horizontal visibility only for the ordinary Element focus path.
    /// BoundingBoxForScrollIntoView reads this same resident LayoutObject.
    pub fn ScrollFocusIntoView(
        &mut self,
        preserve_partial_horizontal_position: bool,
    ) -> NativeScrollResult {
        let mut params = ScrollIntoViewParams {
            align_x: ScrollAlignment::CenterIfNeeded(),
            align_y: ScrollAlignment::CenterIfNeeded(),
            ..ScrollIntoViewParams::default()
        };
        if preserve_partial_horizontal_position {
            params.align_x.rect_partial = ScrollAlignmentBehavior::NoScroll;
        }
        let absolute = unsafe { &*self.object }.AbsoluteBoundingBoxRectForScrollIntoView();
        self.ScrollPhysicalRectToVisible(absolute, params)
    }
    /// ElementFragmentAnchor's default ScrollIntoViewOptions: block Start,
    /// inline Nearest, behavior Auto. Alignment belongs to the live style.
    /// scroll_into_view_util.cc:693-739,763-800.
    pub fn ScrollFragmentAnchorIntoView(&mut self) -> NativeScrollResult {
        let style = unsafe { &*self.object }.StyleRef();
        let mut params = ScrollIntoViewParams::default();
        let alignment = match style.GetWritingDirection().BlockStart() {
            foundation::PhysicalDirection::kUp => ScrollAlignmentBehavior::Top,
            foundation::PhysicalDirection::kDown => ScrollAlignmentBehavior::Bottom,
            foundation::PhysicalDirection::kLeft => ScrollAlignmentBehavior::Left,
            foundation::PhysicalDirection::kRight => ScrollAlignmentBehavior::Right,
        };
        let always = ScrollAlignment {
            rect_visible: alignment,
            rect_hidden: alignment,
            rect_partial: alignment,
        };
        if style.IsHorizontalWritingMode() {
            params.align_y = always;
        } else {
            params.align_x = always;
        }
        self.ScrollElementBoundingBoxToVisible(params)
    }
    /// Element::scrollIntoViewWithOptions (element.cc:2296-2317) and
    /// Element::ScrollIntoViewNoVisualUpdate (element.cc:2321-2361): the
    /// options resolve against this element's style
    /// (scroll_into_view_util::CreateScrollIntoViewParams,
    /// scroll_into_view_util.cc:763-798), then BoundingBoxForScrollIntoView
    /// is scrolled into view through every scroll container and the
    /// LayoutView (ScrollRectToVisible). The caller ran
    /// Document::UpdateStyleAndLayoutForNode.
    pub fn ScrollIntoViewWithOptions(
        &mut self,
        options: ScrollIntoViewOptions,
    ) -> NativeScrollResult {
        let style = unsafe { &*self.object }.StyleRef();
        let writing = style.GetWritingDirection();
        let directions = [
            writing.InlineStart(),
            writing.InlineEnd(),
            writing.BlockStart(),
            writing.BlockEnd(),
        ];
        let horizontal = style.IsHorizontalWritingMode();
        // ResolveAutoAlignment (scroll_into_view_util.cc:540-555): without
        // the experimental ScrollIntoViewAlignAuto feature, auto is block
        // start and inline nearest.
        let block = match options.block {
            ScrollLogicalPosition::Auto => ScrollLogicalPosition::Start,
            position => position,
        };
        let inline = match options.inline_position {
            ScrollLogicalPosition::Auto => ScrollLogicalPosition::Nearest,
            position => position,
        };
        let params = ScrollIntoViewParams {
            align_x: ResolveToPhysicalAlignment(inline, block, true, horizontal, directions),
            align_y: ResolveToPhysicalAlignment(inline, block, false, horizontal, directions),
            behavior: options.behavior,
            ..ScrollIntoViewParams::default()
        };
        self.ScrollElementBoundingBoxToVisible(params)
    }
    /// ScrollMarkerGroupPseudoElement::ActivateScrollMarker's scroll
    /// (scroll_marker_group_pseudo_element.cc:96-104): this source is the
    /// ::scroll-marker's ultimate originating element (Element::
    /// ScrollIntoViewNoVisualUpdate of a PseudoElement targets its
    /// originating element's LayoutObject, and the marker's
    /// AbsoluteBoundingBoxRectForScrollIntoView is that element's box,
    /// element.cc:2321-2361, layout_object.cc:2184-2222), aligned by
    /// CreateScrollIntoViewParamsForScrollMarkerTarget (its scroll-snap-align,
    /// none taken as start; behavior auto, scroll_marker_group_pseudo_
    /// element.cc:17-45), bubbling up to the scroll container `container_id`
    /// names (the group's ultimate originating element) and including that
    /// box itself when `include_self`.
    pub fn ScrollMarkerTargetIntoView(
        &mut self,
        container_id: u64,
        include_self: bool,
    ) -> NativeScrollResult {
        let object = unsafe { &*self.object };
        let style = object.StyleRef();
        let mut params = ScrollIntoViewParams {
            align_x: ScrollMarkerTargetAlignment(style, true),
            align_y: ScrollMarkerTargetAlignment(style, false),
            include_self,
            ..ScrollIntoViewParams::default()
        };
        let container = self
            ._engine
            .GetLayoutTree()
            .and_then(|tree| tree.GetLayoutObjectForNode(container_id))
            .map_or(std::ptr::null(), |container| container as *const LayoutObject);
        let bounds = object.AbsoluteBoundingBoxRectForScrollIntoView();
        let margin = style.ScrollMarginStrut();
        let Some(box_) = self.Box() else {
            return NativeScrollResult::default();
        };
        // ScrollRectToVisible, scroll_into_view_util.cc:578-599.
        params.is_for_scroll_sequence |= params.scroll_type
            == layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic;
        if self.object != box_ as *const LayoutBox as *mut LayoutObject {
            params.include_self = true;
        }
        box_.ScrollRectToVisibleInContainer(bounds, params, margin, container)
    }
    /// Element::scrollIntoViewIfNeeded (element.cc:2363-2385): both axes
    /// CenterIfNeeded, or ToEdgeIfNeeded, over BoundingBoxForScrollIntoView.
    pub fn ScrollIntoViewIfNeeded(&mut self, center_if_needed: bool) -> NativeScrollResult {
        let alignment = if center_if_needed {
            ScrollAlignment::CenterIfNeeded()
        } else {
            ScrollAlignment::ToEdgeIfNeeded()
        };
        self.ScrollElementBoundingBoxToVisible(ScrollIntoViewParams {
            align_x: alignment,
            align_y: alignment,
            ..ScrollIntoViewParams::default()
        })
    }
    /// scroll_into_view_util::PerformBubblingScrollIntoViewWithResult past a
    /// child frame's LayoutView (scroll_into_view_util.cc:449-476): this
    /// source is the child frame's owner element, `bubble` the child walk's
    /// remaining rect, params and scroll margin. The walk continues from the
    /// owner's EnclosingBox through this frame's scrollers and LayoutView,
    /// and may bubble again into this frame's own parent.
    pub fn ScrollRectToVisibleFromChildFrame(
        &mut self,
        bubble: NativeScrollBubble,
    ) -> NativeScrollResult {
        LayoutBox::ScrollRectToVisibleFromChildFrame(
            unsafe { &*self.object },
            bubble.rect,
            bubble.params,
            bubble.margin,
        )
    }
    pub fn ScrollRectToVisible(
        &mut self,
        absolute_rect: LayoutRect,
        params: ScrollIntoViewParams,
    ) -> NativeScrollResult {
        self.ScrollPhysicalRectToVisible(
            PhysicalRect::new(
                Physical(Offset {
                    x: absolute_rect.x,
                    y: absolute_rect.y,
                }),
                PhysicalSize::new(
                    LayoutUnit::from_f64(absolute_rect.width),
                    LayoutUnit::from_f64(absolute_rect.height),
                ),
            ),
            params,
        )
    }
    /// Element::BoundingBoxForScrollIntoView consumes this exact resident
    /// object's source geometry. Alignment comes from the DOM/editing caller.
    pub(crate) fn ScrollElementBoundingBoxToVisible(
        &mut self,
        params: ScrollIntoViewParams,
    ) -> NativeScrollResult {
        let bounds = unsafe { &*self.object }.AbsoluteBoundingBoxRectForScrollIntoView();
        self.ScrollPhysicalRectToVisible(bounds, params)
    }
    // scroll_into_view_util.cc:574-604. The source target style supplies
    // scroll-margin even when its enclosing box belongs to another node.
    fn ScrollPhysicalRectToVisible(
        &mut self,
        absolute_rect: PhysicalRect,
        mut params: ScrollIntoViewParams,
    ) -> NativeScrollResult {
        let Some(box_) = self.Box() else {
            return NativeScrollResult::default();
        };
        // ScrollRectToVisible, scroll_into_view_util.cc:598-599.
        params.is_for_scroll_sequence |= params.scroll_type
            == layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic;
        if self.object != box_ as *const LayoutBox as *mut LayoutObject {
            params.include_self = true;
        }
        box_.ScrollRectToVisibleWithMargin(
            absolute_rect,
            params,
            unsafe { &*self.object }.StyleRef().ScrollMarginStrut(),
        )
    }
}

/// HTMLInputElement::GetLayoutBoxForScrolling, html_input_element.cc:
/// 2613-2617: `if (IsTextField() && InnerEditorElement()) return
/// InnerEditorElement()->GetLayoutBox();`. Some(box) for a text field with
/// an InnerEditorElement (the box is null when the editor has none, as
/// Node::GetLayoutBox is); None when the override falls back to
/// Element::GetLayoutBoxForScrolling. The native text-field owner retains
/// its actual InnerEditorElement.
fn TextFieldInnerEditorLayoutBox(object: &LayoutObject) -> Option<*mut LayoutBox> {
    if !object.IsTextField() {
        return None;
    }
    let host = object
        .GetNode()
        .expect("native text field retains its source TextControlElement");
    let editor = host.TextControlInnerEditorElement()?;
    // Node::GetLayoutBox (node.h).
    Some(foundation::DynamicTo::<LayoutBox>(
        crate::internal::layout_object::LayoutObjectFromNode(editor),
    ))
}

impl LayoutEngine {
    /// The node whose resident box Element::GetLayoutBoxForScrolling
    /// resolves for `node_id`, as the node-keyed scroll doors name it
    /// (ScrollOffsetForNode, SetScrollOffset, the scroll metrics): a text
    /// field's InnerEditorElement (HTMLInputElement::GetLayoutBoxForScrolling,
    /// html_input_element.cc:2613-2617), None when that editor has no box;
    /// otherwise `node_id` itself (ContainerNode::GetLayoutBoxForScrolling,
    /// container_node.cc:915-922; the document element's viewport scroller
    /// stays named by the document element, GetScrollerObjectForNode). The
    /// caller holds the Document lease (LayoutObject::GetNode).
    pub fn LayoutBoxForScrollingNode(&self, node_id: u64) -> Option<u64> {
        let Some(tree) = self.GetLayoutTree() else {
            return Some(node_id);
        };
        let _scope = self.NativeScrollPassScope();
        let Some(object) = tree.GetLayoutObjectForNode(node_id) else {
            return Some(node_id);
        };
        match TextFieldInnerEditorLayoutBox(object) {
            Some(editor) => unsafe { editor.as_ref() }?
                .DOMNodeHandle()
                .map(dom_node::Node::Id),
            None => Some(node_id),
        }
    }
}

impl NativeScrollSource<'_> {
    fn BoxForScrolling(&mut self) -> Option<&mut LayoutBox> {
        let object = unsafe { &mut *self.object };
        // HTMLInputElement::GetLayoutBoxForScrolling, cc:2613-2617.
        if let Some(editor) = TextFieldInnerEditorLayoutBox(object) {
            return unsafe { editor.as_mut() };
        }
        // The scrolling element's scroll APIs reach the frame's layout
        // viewport, the LayoutView's PaintLayerScrollableArea
        // (Element::setScrollTop / scrollTo for `ScrollingElementNoLayout()
        // == this` -> LocalDOMWindow::scrollTo -> LocalFrameView::
        // LayoutViewport; Document::GetLayoutBoxForScrolling is the
        // LayoutView). The Page names that scroller by the document element,
        // whose own box is the view's non-scrolling child
        // (LayoutObjectTree::GetScrollerObjectForNode).
        if object.IsDocumentElementBox() {
            return unsafe { foundation::DynamicTo::<LayoutBox>(object.Parent()).as_mut() };
        }
        // ContainerNode::GetLayoutBoxForScrolling, cc:915-922.
        if !object.IsBox() {
            return None;
        }
        let box_ = unsafe { &mut *(self.object as *mut LayoutBox) };
        unsafe { box_.ContentLayoutBox().as_mut() }
    }
    /// ContainerNode::GetLayoutBoxForScrolling, container_node.cc:915-922;
    /// Element::GetPhysicalDirectionForCommand, element.cc:399-429 and
    /// Element::HandleScrollByPageCommand, element.cc:3172-3196. DOM's active
    /// document check and synchronous style/layout flush precede this port.
    pub fn ScrollByPageCommand(
        &mut self,
        command: NativePageScrollCommand,
    ) -> Option<NativePageScrollRequest> {
        let page_overlap_limit = self._engine.PageOverlapLimit();
        // Exact source box; ordinary inline elements never page an ancestor.
        let content = self.BoxForScrolling()?;
        let area = unsafe { content.GetScrollableArea().as_mut()? };
        let writing = content.StyleRef().GetWritingDirection();
        use foundation::PhysicalDirection::*;
        use NativePageScrollCommand::*;
        let direction = match command {
            Up => kUp,
            Down => kDown,
            Left => kLeft,
            Right => kRight,
            InlineStart => writing.InlineStart(),
            InlineEnd => writing.InlineEnd(),
            BlockStart => writing.BlockStart(),
            BlockEnd => writing.BlockEnd(),
        };
        Some(area.ScrollByPageWithSnap(
            direction,
            page_overlap_limit,
            foundation::RuntimeEnabledFeatures::FractionalScrollOffsetsEnabled(),
        ))
    }
}

impl LayoutEngine {
    /// Borrow the native FrameView-equivalent queue; no tree projection or walk.
    pub fn PendingPostLayoutSnapTargets(&self) -> Vec<NativePendingSnapTarget> {
        let Some(tree) = self.GetLayoutTree() else {
            return Vec::new();
        };
        let root = tree.Root();
        assert!(root.IsLayoutView());
        unsafe {
            &*(root as *const LayoutObject as *const crate::internal::layout_view::LayoutView)
        }
        .PendingPostLayoutSnapTargets()
    }
    pub fn ResolvePendingPostLayoutSnaps(
        &mut self,
        animation_states: &[NativeSnapAnimationState],
        should_defer_layout_snap: bool,
    ) -> Vec<NativeLayoutSnapPlan> {
        let Some(tree) = self.GetLayoutTree() else {
            return Vec::new();
        };
        let root = tree.Root() as *const LayoutObject;
        assert!(unsafe { &*root }.IsLayoutView());
        let _scope = self.NativeScrollPassScope();
        unsafe { &*(root as *const crate::internal::layout_view::LayoutView) }
            .ResolvePendingPostLayoutSnaps(animation_states, should_defer_layout_snap)
    }
}

impl LayoutEngine {
    pub fn UpdatePendingSnapData(&mut self) {
        let Some(tree) = self.GetLayoutTree() else {
            return;
        };
        let root = tree.Root() as *const LayoutObject;
        assert!(unsafe { &*root }.IsLayoutView());
        let _scope = self.NativeScrollPassScope();
        unsafe { &*(root as *const crate::internal::layout_view::LayoutView) }
            .ExecutePendingSnapDataUpdates();
    }
}

impl NativeScrollSource<'_> {
    /// Source Element::SetHasFocusWithinUpToAncestor's already selected snap
    /// container, element.cc:9168-9178; no selection or animation is triggered.
    pub fn IsSnapContainerForFocus(&mut self) -> bool {
        self.BoxForScrolling().is_some_and(|box_| {
            !box_.GetScrollableArea().is_null() && !box_.StyleRef().GetScrollSnapType().is_none
        })
    }
    pub fn UpdateFocusDataForSnapAreas(&mut self) {
        let Some(content) = self.BoxForScrolling() else {
            return;
        };
        if content.StyleRef().GetScrollSnapType().is_none {
            return;
        }
        if let Some(area) = unsafe { content.GetScrollableArea().as_mut() } {
            area.UpdateFocusDataForSnapAreas();
        }
    }
}

impl NativeScrollSource<'_> {
    pub fn ScrollElementIdentity(&mut self) -> Option<foundation::CompositorElementId> {
        let box_ = self.BoxForScrolling()?;
        Some(unsafe { box_.GetScrollableArea().as_ref()? }.GetScrollElementId())
    }
    /// ScrollAnimatorCompositorCoordinator::CompositorOffsetFromBlinkOffset.
    /// The scroll tree stores positions relative to the area's scroll origin.
    pub fn ScrollOffsetToPosition(&mut self, offset: gfx::Vector2dF) -> Option<gfx::PointF> {
        let area = unsafe { self.BoxForScrolling()?.GetScrollableArea().as_ref()? };
        Some(area.ScrollOffsetToPosition(&offset))
    }
    pub fn ScrollFinishedSnapTargets(
        &mut self,
        expected: foundation::CompositorElementId,
    ) -> Option<NativeSnapTargetNotification> {
        let area = unsafe { self.BoxForScrolling()?.GetScrollableArea().as_mut()? };
        if area.GetScrollElementId() != expected {
            return None;
        }
        area.ScrollFinishedSnapTargets()
    }
}

impl NativeScrollSource<'_> {
    pub fn SetCompositorSnapTargetIds(
        &mut self,
        expected: foundation::CompositorElementId,
        targets: scroll_snap::scroll_snap_data::TargetSnapAreaElementIds,
    ) -> bool {
        let Some(box_) = self.BoxForScrolling() else {
            return false;
        };
        let Some(area) = (unsafe { box_.GetScrollableArea().as_mut() }) else {
            return false;
        };
        area.GetScrollElementId() == expected && area.SetTargetSnapAreaElementIds(targets)
    }
}

mod overscroll_source;

/// Source PLSA.cc:3527-3567. The native style chooses the logical axes;
/// DOM alone resolves arena membership and pseudo parent retargeting.
#[derive(Clone, Copy, Debug)]
pub struct NativeSnapNotificationNodes {
    pub event_target: u64,
    pub block: Option<u64>,
    pub inline: Option<u64>,
    pub x: Option<u64>,
    pub y: Option<u64>,
}
impl NativeScrollSource<'_> {
    pub fn SnapNotificationNodes(
        &self,
        notification: NativeSnapTargetNotification,
    ) -> Option<NativeSnapNotificationNodes> {
        let box_ = self.Box()?;
        let area = unsafe { box_.GetScrollableArea().as_ref()? };
        if area.HasBeenDisposed()
            || area.GetScrollElementId() != notification.target.scroll_element_id
        {
            return None;
        }
        let mut node = box_.DOMNodeHandle();
        if node.is_none() {
            if let Some(parent) =
                unsafe { box_.Parent().as_ref() }.filter(|parent| parent.IsFieldset())
            {
                node = parent.DOMNodeHandle();
            }
        }
        let node = node?;
        // CompositorElementId carries a DOMNodeId namespace (source
        // compositor_element_id.cc:51-61); never interpret scroll/layer ids.
        let decode = |id: scroll_snap::ElementId| {
            if !id.IsValid() {
                return None;
            }
            let native = foundation::CompositorElementId::new(id.GetInternalValue());
            assert_eq!(
                foundation::NamespaceFromCompositorElementId(native),
                foundation::CompositorElementIdNamespace::kDOMNodeId
            );
            Some(
                id.GetInternalValue()
                    >> (foundation::compositor_element_id::kCompositorNamespaceBitCount
                        + foundation::compositor_element_id::kCompositorReservedBitCount),
            )
        };
        let x = notification.targets.and_then(|targets| decode(targets.x));
        let y = notification.targets.and_then(|targets| decode(targets.y));
        let horizontal = box_.StyleRef().GetWritingDirection().IsHorizontal();
        Some(NativeSnapNotificationNodes {
            event_target: node.Id(),
            block: if horizontal { y } else { x },
            inline: if horizontal { x } else { y },
            x,
            y,
        })
    }
}

impl NativeScrollSource<'_> {
    pub fn CompositorSnapChangingNotification(
        &mut self,
        expected: foundation::CompositorElementId,
        targets: scroll_snap::scroll_snap_data::TargetSnapAreaElementIds,
    ) -> Option<NativeSnapTargetNotification> {
        let box_ = self.BoxForScrolling()?;
        let area = unsafe { box_.GetScrollableArea().as_mut() }?;
        if area.GetScrollElementId() != expected || area.HasBeenDisposed() {
            return None;
        }
        area.CompositorSnapChangingNotification(targets)
    }
}

impl NativeScrollSource<'_> {
    /// spatial_navigation.cc:356-375,403-437: the queried node's own box is
    /// used for overflow classification; its canonical scrolling box supplies
    /// the actual retained ScrollableArea identity.
    pub fn SpatialScrollableArea(
        &mut self,
    ) -> Option<(
        crate::engine::scroll::autoscroll_source::NativeLogicalScrollArea,
        bool,
        bool,
        bool,
        bool,
        bool,
    )> {
        let object = unsafe { &*self.object };
        let original = unsafe { foundation::DynamicTo::<LayoutBox>(object).as_ref() }?;
        let facts = (
            original.HasScrollableOverflowX(),
            original.HasScrollableOverflowY(),
            original.IsUserScrollable(),
            object.StyleRef().OverflowX() == style_values::EOverflow::kHidden,
            object.StyleRef().OverflowY() == style_values::EOverflow::kHidden,
        );
        let scrolling = self.BoxForScrolling()?;
        let area = crate::engine::scroll::autoscroll_source::NativeLogicalScrollArea::FromPointer(
            scrolling.GetScrollableArea(),
        )?;
        Some((area, facts.0, facts.1, facts.2, facts.3, facts.4))
    }
}
