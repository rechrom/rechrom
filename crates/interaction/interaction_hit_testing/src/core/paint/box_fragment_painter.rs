/*
 * Copyright (C) 2017 The Chromium Authors
 * Use of this source code is governed by a BSD-style license that can be
 * found in the Chromium LICENSE file.
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/paint/box_fragment_painter.h:68-84,224-324,334-340
// Source: third_party/blink/renderer/core/paint/box_fragment_painter.cc:102-258,323-393,598-607,2220-3019
// Only the hit-test execution ranges of this shared source are translated.
// The cursors borrow resident FragmentItems/PhysicalFragment links; they do
// not retain geometry, source styles, LayoutObjects, or a second fragment tree.

use foundation::{PhysicalOffset, PhysicalRect};
use style_values::{EPointerEvents, EVisibility};

use crate::core::layout::hit_test_location::HitTestLocation;
use crate::core::layout::hit_test_phase::HitTestPhase;
use crate::core::layout::hit_test_request::ListBasedHitTestBehavior;
use crate::core::layout::hit_test_result::{
    HitTestResult, HitTestResultRequest, HitTestNode,
};
use crate::core::layout::pointer_events_hit_rules::{EHitTesting, PointerEventsHitRules};

// Rust-only, call-scoped projections of source flags. An adapter reads these
// directly from the same resident fragment; no flag/geometry cache is kept.
#[derive(Clone, Copy, Default)]
pub struct FragmentFlags {
    pub can_traverse: bool,
    pub first_for_node: bool,
    pub can_paint_multiple_fragments: bool,
    pub hidden_for_paint: bool,
    pub atomic_inline: bool,
    pub self_painting_layer: bool,
    pub table_part: bool,
    pub table_row: bool,
    pub table_section: bool,
    pub svg_text: bool,
    pub opaque: bool,
    pub inline_box: bool,
    pub block_in_inline: bool,
    pub floating: bool,
    pub painted_atomically: bool,
    pub floating_descendants: bool,
    pub destroyed_or_moved: bool,
    pub clip_overflow: bool,
    pub scroll_container: bool,
    pub non_overlay_overscroll_container: bool,
    pub non_visible_overflow: bool,
    pub is_box: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    Text,
    Line,
    Box,
}
#[derive(Clone, Copy)]
pub struct ItemFlags {
    pub kind: ItemKind,
    pub hidden_for_paint: bool,
    pub svg_text: bool,
    pub svg_bounding_box_transform: bool,
    pub svg_inline: bool,
    pub self_painting_layer: bool,
    pub floating: bool,
    pub inline_box: bool,
    pub block_in_inline: bool,
    pub ellipsis: bool,
    pub destroyed_or_moved: bool,
}

// Source: .cc:102-183,2298-2313,2338-2367,2539-2547,2655
// The painter reads the canonical ComputedStyle owner of the fragment/item.
pub use layout_style::style::computed_style::ComputedStyle;
// Source: .cc:110-114 (the table-part display exception of IsVisibleToPaint).
fn IsTableBackgroundDisplay(style: &ComputedStyle) -> bool {
    matches!(
        style.Display(),
        style_values::EDisplay::kTableRowGroup
            | style_values::EDisplay::kTableRow
            | style_values::EDisplay::kTableColumn
            | style_values::EDisplay::kTableColumnGroup
    )
}

// Source: .cc:188-258. The culled-inline ancestor walk reads the resident
// LayoutObject identities and sibling links directly.
pub use ::layout::queries::hit_test::LayoutObject;
fn LayoutObjectIdentity(object: &LayoutObject) -> usize {
    object as *const LayoutObject as usize
}
fn ParentLayoutObject(object: &LayoutObject) -> Option<&LayoutObject> {
    unsafe { object.Parent().as_ref() }
}
fn HasPreviousOrNextSibling(object: &LayoutObject) -> bool {
    !object.PreviousSibling().is_null() || !object.NextSibling().is_null()
}
// LayoutObject::IsDescendantOf (layout_object.cc).
fn IsDescendantOf(object: &LayoutObject, ancestor: &LayoutObject) -> bool {
    let mut parent = ParentLayoutObject(object);
    while let Some(current) = parent {
        if std::ptr::eq(current, ancestor) {
            return true;
        }
        parent = ParentLayoutObject(current);
    }
    false
}

// The resident PhysicalFragment / FragmentItem the painter walks
// (physical_fragment.h, fragment_item.h); child and item links borrow the
// native owner.
pub use crate::resident::{FragmentChildren, FragmentLink, ResidentFragment, ResidentFragmentItem};
// Keep the existing painter input path for the source InlineCursor owner.
pub use crate::core::layout::inline::inline_cursor::InlineCursor;

// Source: .cc:102-130
fn IsVisibleToPaintFragment(fragment: &ResidentFragment<'_>) -> bool {
    let flags = fragment.Flags();
    if flags.hidden_for_paint {
        return false;
    }
    let style = fragment.Style();
    if style.Visibility() != EVisibility::kVisible && !IsTableBackgroundDisplay(style) {
        return false;
    }
    if flags.atomic_inline
        && flags.self_painting_layer
        && fragment.AtomicInlineItemHiddenForPaint()
    {
        return false;
    }
    true
}
// Source: .cc:132-142
fn IsVisibleToHitTestStyle(
    style: &ComputedStyle,
    request: &HitTestResultRequest<'_, ()>,
) -> bool {
    request.IgnorePointerEventsNone() || style.UsedPointerEvents() != EPointerEvents::kNone
}
// Source: .cc:144-165
fn IsVisibleToHitTestItem(
    item: &ResidentFragmentItem<'_>,
    request: &HitTestResultRequest<'_, ()>,
) -> bool {
    let flags = item.Flags();
    let style = item.Style();
    if !flags.svg_text {
        return !flags.hidden_for_paint
            && style.Visibility() == EVisibility::kVisible
            && IsVisibleToHitTestStyle(style, request);
    }
    if flags.hidden_for_paint {
        return false;
    }
    let rules = PointerEventsHitRules::new(
        EHitTesting::kSvgTextHitTesting,
        request,
        style.UsedPointerEvents(),
    );
    if rules.require_visible && style.Visibility() != EVisibility::kVisible {
        return false;
    }
    if rules.can_hit_bounding_box
        || (rules.can_hit_stroke && (style.HasStroke() || !rules.require_stroke))
        || (rules.can_hit_fill && (style.HasFill() || !rules.require_fill))
    {
        return IsVisibleToHitTestStyle(style, request);
    }
    false
}
// Source: .cc:167-183
fn IsVisibleToHitTestFragment(
    fragment: &ResidentFragment<'_>,
    request: &HitTestResultRequest<'_, ()>,
) -> bool {
    if !IsVisibleToHitTestStyle(fragment.Style(), request) {
        return false;
    }
    if IsVisibleToPaintFragment(fragment) {
        return true;
    }
    request.IsHitTestVisualOverflow() && fragment.Flags().table_part
}

// Source: .cc:185-234
fn HitTestCulledInlineAncestors(
    result: &mut HitTestResult<'_, ()>,
    parent_cursor: InlineCursor<'_>,
    mut current: &LayoutObject,
    limit: &LayoutObject,
    previous_sibling: Option<&ResidentFragmentItem<'_>>,
    location: &HitTestLocation,
    offset: PhysicalOffset,
    queries: &ResidentFragment<'_>,
) -> bool {
    // Chromium's native InlineCursor guarantees a strict descendant here.
    // Resident item projections can also expose the container's own item; in
    // that case there are no culled ancestors between the two objects.
    if LayoutObjectIdentity(current) == LayoutObjectIdentity(limit)
        || !IsDescendantOf(current, limit)
    {
        return false;
    }
    debug_assert!(
        LayoutObjectIdentity(current) != LayoutObjectIdentity(limit)
            && IsDescendantOf(current, limit)
    );
    if previous_sibling
        .is_some_and(|s| LayoutObjectIdentity(current) == LayoutObjectIdentity(s.LayoutObject()))
    {
        return false;
    }
    while let Some(parent) = ParentLayoutObject(current) {
        if LayoutObjectIdentity(parent) == LayoutObjectIdentity(limit) {
            break;
        }
        if HasPreviousOrNextSibling(current)
            && previous_sibling
                .is_some_and(|s| !s.Flags().floating && IsDescendantOf(s.LayoutObject(), parent))
        {
            break;
        }
        if parent.IsLayoutInline()
            && queries.HitTestCulledInline(parent, result, location, offset, parent_cursor.clone())
        {
            return true;
        }
        current = parent;
    }
    false
}
// Source: .cc:236-258
fn HitTestCulledInlineAncestorsForItem(
    result: &mut HitTestResult<'_, ()>,
    container: &ResidentFragment<'_>,
    parent_cursor: InlineCursor<'_>,
    item: &ResidentFragmentItem<'_>,
    previous_sibling: Option<&ResidentFragmentItem<'_>>,
    location: &HitTestLocation,
    physical_offset: PhysicalOffset,
) -> bool {
    if item.Flags().ellipsis {
        return false;
    }
    let fallback = physical_offset - item.OffsetInContainerFragment();
    HitTestCulledInlineAncestors(
        result,
        parent_cursor,
        item.LayoutObject(),
        container.SelfOrContainerLayoutObject(),
        previous_sibling,
        location,
        fallback,
        container,
    )
}

// Source: .cc:323-347
pub fn HitTestAllPhasesInFragment(
    fragment: &ResidentFragment<'_>,
    location: &HitTestLocation,
    offset: PhysicalOffset,
    result: &mut HitTestResult<'_, ()>,
) -> bool {
    let flags = fragment.Flags();
    if !flags.can_traverse {
        if !flags.first_for_node && !flags.can_paint_multiple_fragments {
            return false;
        }
        return fragment
            .LegacyHitTestAllPhases(result, location, offset);
    }
    if !fragment.MayIntersect(result, location, offset) {
        return false;
    }
    BoxFragmentPainter::new(fragment).HitTestAllPhases(result, location, offset)
}
// Source: .cc:349-374
pub fn HitTestReplacedNormalFlowInline(
    fragment: &ResidentFragment<'_>,
    result: &mut HitTestResult<'_, ()>,
    location: &HitTestLocation,
    offset: PhysicalOffset,
    phase: HitTestPhase,
) -> bool {
    if phase != HitTestPhase::kForeground {
        return false;
    }
    let geometry = fragment;
    if !geometry.HasLayer() || !geometry.ShouldPaintReplacedNormalFlowInline() {
        return false;
    }
    if !geometry.MayIntersect(result, location, offset) {
        return false;
    }
    geometry.HitTestReplacedNormalFlowInline(result, location)
}
// Source: .cc:376-393
pub fn NodeAtPointInFragment(
    fragment: &ResidentFragment<'_>,
    location: &HitTestLocation,
    offset: PhysicalOffset,
    phase: HitTestPhase,
    result: &mut HitTestResult<'_, ()>,
) -> bool {
    let flags = fragment.Flags();
    if !flags.can_traverse {
        if !flags.first_for_node && !flags.can_paint_multiple_fragments {
            return false;
        }
        return fragment
            .LegacyNodeAtPoint(result, location, offset, phase);
    }
    if !fragment.MayIntersect(result, location, offset) {
        return false;
    }
    BoxFragmentPainter::new(fragment).NodeAtPoint(result, location, offset, phase)
}

// Source: .h:226-256. The mutable result borrow stays at the same address for
// the complete traversal; adjusted contexts only reborrow this same result.
pub struct HitTestContext<'l, 'r, 'q> {
    pub phase: HitTestPhase,
    pub location: &'l HitTestLocation,
    pub inline_root_offset: PhysicalOffset,
    pub result: &'r mut HitTestResult<'q, ()>,
}
// Kept: two impls (PhysicalRect, gfx::QuadF) for the source's overloaded
// hit-test bounds.
pub trait HitTestBounds {
    fn Add(
        &self,
        result: &mut HitTestResult<'_, ()>,
        node: Option<HitTestNode>,
        location: &HitTestLocation,
    ) -> ListBasedHitTestBehavior;
}
impl HitTestBounds for PhysicalRect {
    fn Add(
        &self,
        result: &mut HitTestResult<'_, ()>,
        node: Option<HitTestNode>,
        location: &HitTestLocation,
    ) -> ListBasedHitTestBehavior {
        result.AddNodeToListBasedTestResult(node, location, self)
    }
}
impl HitTestBounds for gfx::QuadF {
    fn Add(
        &self,
        result: &mut HitTestResult<'_, ()>,
        node: Option<HitTestNode>,
        location: &HitTestLocation,
    ) -> ListBasedHitTestBehavior {
        result.AddNodeToListBasedTestResultQuad(node, location, self)
    }
}
impl HitTestContext<'_, '_, '_> {
    // Source: .h:230-237; .cc:2220-2230
    pub fn AddNodeToResult<B: HitTestBounds>(
        &mut self,
        node: Option<HitTestNode>,
        fragment: &ResidentFragment<'_>,
        bounds: &B,
        offset: PhysicalOffset,
    ) -> bool {
        if node.is_some() && self.result.InnerNode().is_none() {
            self.result.SetNodeAndFragmentPosition(
                node.clone(),
                fragment.ResultFragment(),
                *self.location.Point() - offset,
            );
        }
        bounds.Add(self.result, node, self.location) == ListBasedHitTestBehavior::kStopHitTesting
    }
    // Source: .h:238-246; .cc:2232-2241
    pub fn AddNodeToResultWithContentOffset<B: HitTestBounds>(
        &mut self,
        node: Option<HitTestNode>,
        container: &ResidentFragment<'_>,
        bounds: &B,
        mut offset: PhysicalOffset,
    ) -> bool {
        if container.Flags().scroll_container {
            offset += container.ScrolledContentOffset();
        }
        self.AddNodeToResult(node, container, bounds, offset)
    }
}

// Source: .h:337-340. These are references into the canonical native owners.
pub struct BoxFragmentPainter<'a> {
    box_fragment_: &'a ResidentFragment<'a>,
    inline_box_cursor_: Option<InlineCursor<'a>>,
    box_item_: Option<&'a ResidentFragmentItem<'a>>,
}
impl<'a> BoxFragmentPainter<'a> {
    pub fn new(fragment: &'a ResidentFragment<'a>) -> Self {
        Self {
            box_fragment_: fragment,
            inline_box_cursor_: None,
            box_item_: None,
        }
    }
    pub fn WithInlineItem(
        fragment: &'a ResidentFragment<'a>,
        cursor: InlineCursor<'a>,
        item: &'a ResidentFragmentItem<'a>,
    ) -> Self {
        Self {
            box_fragment_: fragment,
            inline_box_cursor_: Some(cursor),
            box_item_: Some(item),
        }
    }

    // Source: .cc:598-607
    fn InkOverflowIncludingFilters(&self) -> PhysicalRect {
        if let Some(item) = self.box_item_ {
            return self
                .box_fragment_
                .ApplyFiltersToRect(item.SelfInkOverflowRect());
        }
        debug_assert!(!self.box_fragment_.Flags().inline_box);
        self.box_fragment_
            .VisualOverflowRectIncludingFilters()
    }

    // Source: .h:68-75; .cc:2243-2249
    pub fn NodeAtPoint(
        &self,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
        phase: HitTestPhase,
    ) -> bool {
        self.NodeAtPointWithInlineRoot(result, location, offset, offset, phase)
    }
    // Source: .h:76-80; .cc:2251-2259
    pub fn NodeAtPointWithInlineRoot(
        &self,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
        inline_root_offset: PhysicalOffset,
        phase: HitTestPhase,
    ) -> bool {
        self.NodeAtPointWithContext(
            &mut HitTestContext {
                phase,
                location,
                inline_root_offset,
                result,
            },
            offset,
        )
    }

    // Source: .h:263-264; .cc:2261-2425
    pub fn NodeAtPointWithContext(
        &self,
        hit: &mut HitTestContext<'_, '_, '_>,
        offset: PhysicalOffset,
    ) -> bool {
        let fragment = self.box_fragment_;
        let flags = fragment.Flags();
        let geometry = fragment;
        debug_assert!(geometry.MayIntersect(hit.result, hit.location, offset));
        if !flags.first_for_node && !flags.can_paint_multiple_fragments {
            return false;
        }
        if hit.phase == HitTestPhase::kForeground
            && !flags.self_painting_layer
            && self.HitTestOverflowControl(hit, offset)
        {
            return true;
        }
        let style = fragment.Style();
        let size = fragment.Size();
        // The request never has a stop node (hit_test_request.rs).
        let mut skip_children = geometry.ChildPaintBlockedByDisplayLock();
        if !skip_children && flags.clip_overflow {
            if !flags.self_painting_layer {
                let mut clip = geometry.OverflowClipRect();
                clip.Move(&offset);
                if !hit.location.Intersects(&clip) {
                    skip_children = true;
                }
            }
            if !skip_children && style.HasBorderShape() {
                let mut rect = PhysicalRect::new(offset, size);
                if let Some([top, right, bottom, left]) = geometry.OverflowClipMarginOutsets() {
                    rect.ExpandEdges(top, right, bottom, left);
                }
                skip_children = !hit
                    .location
                    .IntersectsPath(geometry.BorderShapeOuterPath(rect).as_ref());
            } else if !skip_children && style.HasBorderRadius() {
                skip_children = !hit.location.IntersectsContouredRect(
                    geometry
                        .ContouredInnerBorder(PhysicalRect::new(offset, size))
                        .as_ref(),
                );
            }
        }
        if !skip_children {
            if !flags.scroll_container && !flags.non_overlay_overscroll_container {
                if self.HitTestChildren(hit, offset) {
                    return true;
                }
            } else {
                let scrolled =
                    offset - fragment.OverscrollContentOffset() - fragment.ScrolledContentOffset();
                let mut adjusted = HitTestContext {
                    phase: hit.phase,
                    location: hit.location,
                    inline_root_offset: scrolled,
                    result: &mut *hit.result,
                };
                if self.HitTestChildren(&mut adjusted, scrolled) {
                    return true;
                }
            }
        }
        if !hit.result.GetHitTestRequest().IsHitTestVisualOverflow() {
            if style.HasBorderShape() {
                if !hit.location.IntersectsPath(
                    geometry
                        .BorderShapeOuterPath(PhysicalRect::new(offset, size))
                        .as_ref(),
                ) {
                    return false;
                }
            } else if style.HasBorderRadius()
                && self.HitTestClippedOutByBorder(hit.location, offset)
            {
                return false;
            }
        }
        let mut pointer_events_bounding_box = false;
        let mut hit_self = fragment.IsInSelfHitTestingPhase(hit.phase);
        if hit_self {
            if flags.table_row || flags.table_section {
                hit_self = hit.result.GetHitTestRequest().IsHitTestVisualOverflow();
            } else if flags.svg_text {
                pointer_events_bounding_box =
                    style.UsedPointerEvents() == EPointerEvents::kBoundingBox;
                hit_self = pointer_events_bounding_box
                    || hit.result.GetHitTestRequest().IsHitTestVisualOverflow();
            }
        }
        if hit_self {
            if !IsVisibleToHitTestFragment(fragment, hit.result.GetHitTestRequest()) || flags.opaque
            {
                return false;
            }
        } else if flags.opaque
            && hit.result.HasListBasedResult()
            && IsVisibleToHitTestFragment(fragment, hit.result.GetHitTestRequest())
        {
            hit_self = true;
        }
        if hit_self {
            let mut bounds = PhysicalRect::new(offset, size);
            if hit.result.GetHitTestRequest().IsHitTestVisualOverflow() {
                bounds = self.InkOverflowIncludingFilters();
                bounds.Move(&offset);
            } else if pointer_events_bounding_box {
                bounds = PhysicalRect::EnclosingRect(&geometry.ObjectBoundingBox());
            }
            if flags.inline_box {
                bounds = PhysicalRect::from(foundation::ToPixelSnappedRect(bounds));
            }
            if hit.location.Intersects(&bounds) {
                if let Some(item) = self.box_item_.filter(|item| item.Flags().inline_box) {
                    let cursor = self
                        .inline_box_cursor_
                        .as_ref()
                        .expect("inline box item has its native cursor");
                    if hit.AddNodeToResultWithContentOffset(
                        fragment.NodeForHitTest(),
                        cursor.ContainerFragment(),
                        &bounds,
                        offset - item.OffsetInContainerFragment(),
                    ) {
                        return true;
                    }
                } else {
                    if self.UpdateHitTestResultForView(&bounds, hit) {
                        return true;
                    }
                    if hit.AddNodeToResult(fragment.NodeForHitTest(), fragment, &bounds, offset) {
                        return true;
                    }
                }
            }
        }
        false
    }

    // Source: .h:323-324; .cc:2427-2444
    fn UpdateHitTestResultForView(
        &self,
        bounds: &PhysicalRect,
        hit: &mut HitTestContext<'_, '_, '_>,
    ) -> bool {
        let fragment = self.box_fragment_;
        if !fragment.IsLayoutView() || hit.result.InnerNode().is_some() {
            return false;
        }
        let Some(element) = fragment.DocumentElement() else {
            return false;
        };
        let children = fragment.Children();
        for i in 0..children.len() {
            let child = children.at(i);
            if child
                .fragment
                .GetNode()
                .as_ref()
                .is_some_and(|node| node.node == element.node)
            {
                return hit.AddNodeToResultWithContentOffset(
                    Some(element),
                    &child.fragment,
                    bounds,
                    child.offset,
                );
            }
        }
        false
    }
    // Source: .h:82-84; .cc:2446-2468
    pub fn HitTestAllPhases(
        &self,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
    ) -> bool {
        for phase in [
            HitTestPhase::kForeground,
            HitTestPhase::kFloat,
            HitTestPhase::kDescendantBlockBackgrounds,
            HitTestPhase::kSelfBlockBackground,
        ] {
            if self.NodeAtPoint(result, location, offset, phase) {
                return true;
            }
        }
        false
    }
    // Source: .h:302-304; .cc:2470-2511
    fn HitTestTextItem(
        &self,
        hit: &mut HitTestContext<'_, '_, '_>,
        item: &ResidentFragmentItem<'_>,
        cursor: &InlineCursor<'_>,
    ) -> bool {
        debug_assert!(item.Flags().kind == ItemKind::Text);
        if hit.phase != HitTestPhase::kForeground
            || !IsVisibleToHitTestItem(item, hit.result.GetHitTestRequest())
        {
            return false;
        }
        if item.Flags().svg_text && item.Flags().svg_bounding_box_transform {
            let quad = item.SvgUnscaledQuad();
            if !hit.location.Intersects(&quad) {
                return false;
            }
            return hit.AddNodeToResultWithContentOffset(
                item.NodeForHitTest(),
                cursor.ContainerFragment(),
                &quad,
                hit.inline_root_offset,
            );
        }
        let rect = self
            .box_fragment_
            .TextCombineBounds(item, hit.inline_root_offset)
            .unwrap_or_else(|| {
                item.ComputeTextBoundsRectForHitTest(
                    hit.inline_root_offset,
                    hit.result.GetHitTestRequest().IsHitTestVisualOverflow(),
                )
            });
        if !hit.location.Intersects(&rect) {
            return false;
        }
        hit.AddNodeToResultWithContentOffset(
            item.NodeForHitTest(),
            cursor.ContainerFragment(),
            &rect,
            hit.inline_root_offset,
        )
    }
    // Source: .h:309-312; .cc:2513-2584
    fn HitTestLineBoxFragment(
        &self,
        hit: &mut HitTestContext<'_, '_, '_>,
        fragment: &ResidentFragment<'_>,
        cursor: &InlineCursor<'_>,
        offset: PhysicalOffset,
    ) -> bool {
        let item_value = cursor.Current().expect("line box cursor is positioned");
        let item = &item_value;
        let mut overflow = item.InkOverflowRect();
        overflow.Move(&offset);
        if !hit.location.Intersects(&overflow) {
            return false;
        }
        if self.HitTestChildrenInItems(
            hit,
            self.box_fragment_,
            cursor.CursorForDescendants(),
            offset,
        ) {
            return true;
        }
        if hit.phase != HitTestPhase::kForeground
            || !IsVisibleToHitTestFragment(self.box_fragment_, hit.result.GetHitTestRequest())
        {
            return false;
        }
        let overflow_location = item.SelfInkOverflowRect().offset + offset;
        if self.HitTestClippedOutByBorder(hit.location, overflow_location) {
            return false;
        }
        let bounds = PhysicalRect::new(offset, fragment.Size());
        if self.box_fragment_.Style().HasBorderRadius()
            && !hit.location.IntersectsContouredRect(
                self.box_fragment_
                    .ContouredBorder(bounds, false)
                    .as_ref(),
            )
        {
            return false;
        }
        if cursor.ContainerFragment().Flags().svg_text || !hit.location.Intersects(&bounds) {
            return false;
        }
        if fragment.Flags().floating_descendants {
            let mut result = HitTestResult::default();
            let mut float_hit = HitTestContext {
                phase: HitTestPhase::kFloat,
                location: hit.location,
                inline_root_offset: hit.inline_root_offset,
                result: &mut result,
            };
            if self.HitTestChildrenInItems(
                &mut float_hit,
                self.box_fragment_,
                cursor.CursorForDescendants(),
                offset,
            ) {
                return false;
            }
        }
        if fragment.Flags().block_in_inline {
            return false;
        }
        hit.AddNodeToResultWithContentOffset(
            fragment.NodeForHitTest(),
            self.box_fragment_,
            &bounds,
            offset - item.OffsetInContainerFragment(),
        )
    }
    // Source: .h:285-291; .cc:2586-2629
    fn HitTestInlineChildBoxFragment(
        &self,
        hit: &mut HitTestContext<'_, '_, '_>,
        fragment: &ResidentFragment<'_>,
        cursor: &InlineCursor<'_>,
        offset: PhysicalOffset,
    ) -> bool {
        let flags = fragment.Flags();
        let atomic_pass = if flags.floating {
            if hit.phase != HitTestPhase::kFloat {
                return false;
            }
            true
        } else {
            hit.phase == HitTestPhase::kForeground
        };
        if flags.painted_atomically {
            return atomic_pass
                && HitTestAllPhasesInFragment(fragment, hit.location, offset, hit.result);
        }
        if !fragment
            .MayIntersect(hit.result, hit.location, offset)
        {
            return false;
        }
        if flags.inline_box {
            let item_value = cursor.Current().expect("inline fragment cursor has item");
            let item = &item_value;
            return BoxFragmentPainter::WithInlineItem(fragment, cursor.clone(), item)
                .NodeAtPointWithContext(hit, offset);
        }
        debug_assert!(flags.block_in_inline);
        BoxFragmentPainter::new(fragment).NodeAtPointWithContext(hit, offset)
    }
    // Source: .h:292-295; .cc:2631-2669
    fn HitTestChildBoxItem(
        &self,
        hit: &mut HitTestContext<'_, '_, '_>,
        container: &ResidentFragment<'_>,
        item: &ResidentFragmentItem<'_>,
        cursor: &InlineCursor<'_>,
    ) -> bool {
        if !item.Flags().svg_inline {
            let fragment_value = item
                .BoxFragment()
                .expect("non-SVG box item has native box fragment");
            let fragment = &fragment_value;
            return self.HitTestInlineChildBoxFragment(
                hit,
                fragment,
                cursor,
                hit.inline_root_offset + item.OffsetInContainerFragment(),
            );
        }
        let descendants = cursor.CursorForDescendants();
        if descendants.Current().is_some() && self.HitTestItemsChildren(hit, container, descendants)
        {
            return true;
        }
        debug_assert!(cursor.ContainerFragment().Flags().svg_text);
        if item.Style().UsedPointerEvents() != EPointerEvents::kBoundingBox
            || hit.phase != HitTestPhase::kForeground
            || !IsVisibleToHitTestItem(item, hit.result.GetHitTestRequest())
        {
            return false;
        }
        let bounds = PhysicalRect::EnclosingRect(&item.ObjectBoundingBox());
        hit.location.Intersects(&bounds)
            && hit.AddNodeToResultWithContentOffset(
                item.NodeForHitTest(),
                cursor.ContainerFragment(),
                &bounds,
                bounds.offset,
            )
    }
    // Source: .h:265-266; .cc:2671-2695
    fn HitTestChildren(
        &self,
        hit: &mut HitTestContext<'_, '_, '_>,
        offset: PhysicalOffset,
    ) -> bool {
        if let Some(cursor) = self.inline_box_cursor_.as_ref() {
            return self.HitTestChildrenInItems(
                hit,
                self.box_fragment_,
                cursor.CursorForDescendants(),
                offset,
            );
        }
        if let Some(cursor) = self.box_fragment_.Items() {
            return self.HitTestChildrenInItems(hit, self.box_fragment_, cursor, offset);
        }
        if hit.phase == HitTestPhase::kFloat {
            return self.box_fragment_.Flags().floating_descendants
                && self.HitTestFloatingChildren(hit, self.box_fragment_, offset);
        }
        self.HitTestBlockChildren(hit.result, hit.location, offset, hit.phase)
    }
    // Source: .h:267-270; .cc:2697-2706
    fn HitTestChildrenInItems(
        &self,
        hit: &mut HitTestContext<'_, '_, '_>,
        container: &ResidentFragment<'_>,
        children: InlineCursor<'_>,
        _offset: PhysicalOffset,
    ) -> bool {
        children.Current().is_some() && self.HitTestItemsChildren(hit, container, children)
    }
    // Source: .h:271-274; .cc:2708-2774
    fn HitTestBlockChildren(
        &self,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
        mut phase: HitTestPhase,
    ) -> bool {
        if phase == HitTestPhase::kDescendantBlockBackgrounds {
            phase = HitTestPhase::kSelfBlockBackground;
        }
        let children = self.box_fragment_.Children();
        for i in (0..children.len()).rev() {
            let child = children.at(i);
            let fragment = &child.fragment;
            let flags = fragment.Flags();
            debug_assert!(flags.is_box);
            if flags.destroyed_or_moved {
                continue;
            }
            let child_offset = offset + child.offset;
            if flags.self_painting_layer {
                if HitTestReplacedNormalFlowInline(fragment, result, location, child_offset, phase)
                {
                    return true;
                }
                continue;
            }
            if flags.floating {
                continue;
            }
            if flags.painted_atomically {
                if phase != HitTestPhase::kForeground
                    || !HitTestAllPhasesInFragment(fragment, location, child_offset, result)
                {
                    continue;
                }
            } else if !NodeAtPointInFragment(fragment, location, child_offset, phase, result) {
                continue;
            }
            if result.InnerNode().is_some() {
                return true;
            }
            if let Some(node) = fragment.NodeForHitTest() {
                result.SetNodeAndFragmentPosition(
                    Some(node),
                    fragment.ResultFragment(),
                    *location.Point() - offset,
                );
                return true;
            }
            let Some(node) = self.box_fragment_.NodeForHitTest() else {
                return true;
            };
            let scrolled = if self.box_fragment_.Flags().scroll_container {
                self.box_fragment_.ScrolledContentOffset()
            } else {
                PhysicalOffset::default()
            };
            result.SetNodeAndFragmentPosition(
                Some(node),
                self.box_fragment_.ResultFragment(),
                *location.Point() - offset - scrolled,
            );
            return true;
        }
        false
    }
    // Source: .h:334-335; .cc:2776-2799
    fn ShouldHitTestCulledInlineAncestors(
        hit: &HitTestContext<'_, '_, '_>,
        item: &ResidentFragmentItem<'_>,
    ) -> bool {
        if hit.phase != HitTestPhase::kForeground || item.Flags().kind == ItemKind::Line {
            return false;
        }
        if hit.result.GetHitTestRequest().ListBased() {
            return true;
        }
        !item.Flags().block_in_inline
    }
    // Source: .h:275-277; .cc:2801-2869
    fn HitTestItemsChildren(
        &self,
        hit: &mut HitTestContext<'_, '_, '_>,
        container: &ResidentFragment<'_>,
        children: InlineCursor<'_>,
    ) -> bool {
        let mut cursor = children.clone();
        while let Some(item_value) = cursor.Current() {
            let item = &item_value;
            if item.Flags().destroyed_or_moved {
                // The retained Layout result can outlive a moved source
                // object until the next lifecycle commit. Chromium marks this
                // NOTREACHED; the safe resident projection must not dereference
                // that dead object while walking the previous artifact.
                cursor.MoveToPreviousSibling();
                continue;
            }
            if item.Flags().self_painting_layer {
                if let Some(fragment_value) = item.BoxFragment() {
                    let fragment = &fragment_value;
                    if HitTestReplacedNormalFlowInline(
                        fragment,
                        hit.result,
                        hit.location,
                        hit.inline_root_offset + item.OffsetInContainerFragment(),
                        hit.phase,
                    ) {
                        return true;
                    }
                }
                cursor.MoveToPreviousSibling();
                continue;
            }
            match item.Flags().kind {
                ItemKind::Text => {
                    if self.HitTestTextItem(hit, item, &cursor) {
                        return true;
                    }
                }
                ItemKind::Line => {
                    if let Some(fragment_value) = item.LineBoxFragment() {
                        let fragment = &fragment_value;
                        if self.HitTestLineBoxFragment(
                            hit,
                            fragment,
                            &cursor,
                            hit.inline_root_offset + item.OffsetInContainerFragment(),
                        ) {
                            return true;
                        }
                    } else if self.HitTestItemsChildren(
                        hit,
                        container,
                        cursor.CursorForDescendants(),
                    ) {
                        return true;
                    }
                }
                ItemKind::Box => {
                    if self.HitTestChildBoxItem(hit, container, item, &cursor) {
                        return true;
                    }
                }
            }
            cursor.MoveToPreviousSibling();
            if Self::ShouldHitTestCulledInlineAncestors(hit, item) {
                let child_offset = hit.inline_root_offset + item.OffsetInContainerFragment();
                if HitTestCulledInlineAncestorsForItem(
                    hit.result,
                    container,
                    children.clone(),
                    item,
                    cursor.Current().as_ref(),
                    hit.location,
                    child_offset,
                ) {
                    return true;
                }
            }
        }
        false
    }
    // Source: .h:278-280; .cc:2871-2940
    fn HitTestFloatingChildren(
        &self,
        hit: &mut HitTestContext<'_, '_, '_>,
        container: &ResidentFragment<'_>,
        offset: PhysicalOffset,
    ) -> bool {
        debug_assert!(hit.phase == HitTestPhase::kFloat && container.Flags().floating_descendants);
        if let Some(items) = container.Items() {
            if self.HitTestFloatingChildItems(hit, items, offset) {
                return true;
            }
        }
        let children = container.Children();
        for i in (0..children.len()).rev() {
            let child = children.at(i);
            let fragment = &child.fragment;
            let flags = fragment.Flags();
            if flags.destroyed_or_moved || flags.self_painting_layer || !flags.is_box {
                continue;
            }
            let child_offset = offset + child.offset;
            if flags.floating {
                if HitTestAllPhasesInFragment(fragment, hit.location, child_offset, hit.result) {
                    return true;
                }
                continue;
            }
            if flags.painted_atomically || !flags.floating_descendants {
                continue;
            }
            if flags.non_visible_overflow {
                if NodeAtPointInFragment(
                    fragment,
                    hit.location,
                    child_offset,
                    HitTestPhase::kFloat,
                    hit.result,
                ) {
                    return true;
                }
                continue;
            }
            if self.HitTestFloatingChildren(hit, fragment, child_offset) {
                return true;
            }
        }
        false
    }
    // Source: .h:281-283; .cc:2942-2998
    fn HitTestFloatingChildItems(
        &self,
        hit: &mut HitTestContext<'_, '_, '_>,
        children: InlineCursor<'_>,
        offset: PhysicalOffset,
    ) -> bool {
        let mut cursor = children.clone();
        while let Some(item_value) = cursor.Current() {
            let item = &item_value;
            if item.Flags().destroyed_or_moved {
                cursor.MoveToPreviousSibling();
                continue;
            }
            match item.Flags().kind {
                ItemKind::Box => {
                    if let Some(fragment_value) = item.BoxFragment() {
                        let fragment = &fragment_value;
                        let flags = fragment.Flags();
                        if flags.self_painting_layer {
                            cursor.MoveToPreviousSibling();
                            continue;
                        }
                        let child_offset = offset + item.OffsetInContainerFragment();
                        if flags.floating {
                            if HitTestAllPhasesInFragment(
                                fragment,
                                hit.location,
                                child_offset,
                                hit.result,
                            ) {
                                return true;
                            }
                            cursor.MoveToPreviousSibling();
                            continue;
                        }
                        if flags.painted_atomically {
                            cursor.MoveToPreviousSibling();
                            continue;
                        }
                        debug_assert!(flags.inline_box || flags.block_in_inline);
                        if !flags.inline_box {
                            if flags.floating_descendants
                                && self.HitTestFloatingChildren(hit, fragment, child_offset)
                            {
                                return true;
                            }
                            cursor.MoveToPreviousSibling();
                            continue;
                        }
                    }
                    debug_assert!(item.LayoutObject().IsLayoutInline());
                }
                ItemKind::Line => {
                    if item
                        .LineBoxFragment()
                        .is_some_and(|line| !line.Flags().floating_descendants)
                    {
                        cursor.MoveToPreviousSibling();
                        continue;
                    }
                }
                ItemKind::Text => {
                    cursor.MoveToPreviousSibling();
                    continue;
                }
            }
            if self.HitTestFloatingChildItems(hit, cursor.CursorForDescendants(), offset) {
                return true;
            }
            cursor.MoveToPreviousSibling();
        }
        false
    }
    // Source: .h:314-318; .cc:3000-3009
    fn HitTestClippedOutByBorder(
        &self,
        location: &HitTestLocation,
        border_box_location: PhysicalOffset,
    ) -> bool {
        let rect = PhysicalRect::new(border_box_location, self.box_fragment_.Size());
        !location.IntersectsContouredRect(
            self.box_fragment_
                .ContouredBorder(rect, true)
                .as_ref(),
        )
    }
    // Source: .h:320-321; .cc:3011-3019
    fn HitTestOverflowControl(
        &self,
        hit: &mut HitTestContext<'_, '_, '_>,
        offset: PhysicalOffset,
    ) -> bool {
        self.box_fragment_
            .HitTestOverflowControl(hit.result, hit.location, offset)
    }
}

// Source: .h:297-301 declares HitTestTextFragment but this revision has no
// out-of-line definition; the production text path is HitTestTextItem above.
