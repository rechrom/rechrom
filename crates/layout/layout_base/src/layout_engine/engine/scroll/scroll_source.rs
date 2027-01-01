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
use crate::layout_engine::{LayoutEngine, LayoutRect, LayoutWrite};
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
pub struct ScrollOffsetUpdate {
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
pub fn ResolveToPhysicalAlignment(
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
    /// Returns the area's previous and committed offsets, or None if the node
    /// has no resident scrollable area (Chromium has nothing to scroll then).
    pub fn SetScrollOffset(
        &mut self,
        node_id: u64,
        offset: Offset,
        scroll_type: layout_style::style::scroll_enums::mojom::blink::ScrollType,
    ) -> Option<ScrollOffsetUpdate> {
        // ScrollableArea::SetScrollOffset never takes a non-finite offset
        // (ScrollableArea::NormalizeNonFiniteScroll); the caller rejects it.
        if !offset.x.is_finite() || !offset.y.is_finite() {
            return None;
        }
        let before = self.ScrollOffsetForNode(node_id)?;
        // Commit in the same float coordinates as PaintLayerScrollableArea.
        let offset = Offset { x: f64::from(offset.x as f32), y: f64::from(offset.y as f32) };
        if !offset.x.is_finite() || !offset.y.is_finite() {
            return None;
        }
        LayoutWrite(self).CommitScrollOffset(node_id, offset, scroll_type)?;
        Some(ScrollOffsetUpdate { target_node_id: node_id, before, offset })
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

    pub fn BoundingBoxForScrollIntoView(&self, id: u64) -> PhysicalRect {
        let _scope = self.NativeScrollPassScope();
        self.GetLayoutTree()
            .and_then(|t| t.GetLayoutObjectForNode(id))
            .map_or_else(PhysicalRect::default, |o| {
                o.AbsoluteBoundingBoxRectForScrollIntoView()
            })
    }
    /// ScrollMut and ListBoxSelectType::ScrollToOptionTask must borrow the
    /// same service, including when the host omitted interactive scrolling.
    pub fn NativeScrollSource(&mut self, id: u64) -> Option<NativeScrollSource<'_>> {
        let (engine, pass) = self.ScrollEngineMut()?;
        engine.NativeScrollSource(pass, id)
    }
}
impl<'a> LayoutWrite<'a> {
    /// Commit to the resident area. Only a changed offset requires a
    /// paint property update in the next scroll lifecycle.
    pub fn CommitScrollOffset(
        self,
        node_id: u64,
        offset: Offset,
        scroll_type: layout_style::style::scroll_enums::mojom::blink::ScrollType,
    ) -> Option<()> {
        let layout = self.0;
        if layout.GetLayoutTreeMut()?.UpdateScrollOffset(node_id, offset, scroll_type)? {
            layout.scrolled_ids_.insert(node_id);
        }
        Some(())
    }
    pub fn BorrowScrollSource(
        self,
        id: u64,
        frame: NativeScrollFrameGeometry,
    ) -> Option<NativeScrollSource<'a>> {
        let object =
            self.0.GetLayoutTree()?.OutputNode(id)? as *const LayoutObject as *mut LayoutObject;
        let scope = self.0.NativeScrollPassScope();
        Some(NativeScrollSource {
            _scope: scope,
            _engine: self.0,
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
        let Some((scroll, _)) = self._engine.ScrollEngine() else {
            return NativeScrollResult::default();
        };
        let (align_x, align_y) = scroll.ScrollMarkerTargetAlignment(object);
        let mut params = ScrollIntoViewParams {
            align_x,
            align_y,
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
