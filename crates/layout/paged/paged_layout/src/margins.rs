// Copyright 2024 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
//
// Source: Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// third_party/blink/renderer/core/layout/page_container_layout_algorithm.cc:
// 58-96,311-533,781-908 and core/style/content_data.cc:84-123.
use crate::counters::PageCounters;
use crate::margin_sizes::EdgeSizes;
use foundation::{DynamicTo, LayoutUnit, Length, PhysicalRect, String};
use layout_base::{
    box_fragment_builder::BoxFragmentBuilder,
    internal::{
        block_node::BlockNode,
        constraint_space::{AutoSizeBehavior, DecorationPercentageResolutionType},
        constraint_space_builder::ConstraintSpaceBuilder,
        layout_input::NodeKind,
        layout_object_factory_set::{CounterCreation, LayoutObjectCreation},
        layout_view::LayoutView,
        length_utils::{ComputePhysicalMarginsForSize, ResolveAutoMargins},
    },
    layout_counter::LayoutCounter,
    layout_result::EStatus,
};
use layout_geometry::geometry::{
    box_sides::PhysicalBoxSides, box_strut::PhysicalBoxStrut,
    writing_mode_converter::WritingModeConverter,
};
use layout_style::style::{
    computed_style::ComputedStyle,
    content_data::{CounterContentData, ImageContentData, QuoteContentData, TextContentData},
    page_style::{PageMarginSlot, PageMarginsStyle},
};
use std::ptr::{null, null_mut};
use style_values::EPageMarginSafety;

// 311-384. All sixteen positions are physical, including for a vertical
// document. Paint starts at the top left and proceeds clockwise.
pub(super) fn LayoutMarginBoxes(
    page: &mut BoxFragmentBuilder,
    view: *mut LayoutView,
    margins: PhysicalBoxStrut,
    safe_inset: LayoutUnit,
    styles: &PageMarginsStyle,
    counters: &mut PageCounters,
) {
    use PageMarginSlot::*;
    let converter =
        WritingModeConverter::from_logical_size(page.Style().GetWritingDirection(), *page.Size());
    let size = converter.OuterSize();
    let left = margins.left.ClampNegativeToZero();
    let top = margins.top.ClampNegativeToZero();
    let right = margins.right.ClampNegativeToZero();
    let bottom = margins.bottom.ClampNegativeToZero();
    let x = size.width - margins.right;
    let y = size.height - margins.bottom;
    let width = size.width - margins.HorizontalSum();
    let height = size.height - margins.VerticalSum();
    let zero = LayoutUnit::default();
    let mut boxes = MarginBoxes {
        page,
        view,
        safe_inset,
        styles,
        counters,
        converter,
    };
    boxes.Corner(
        TopLeftCorner,
        PhysicalRect::from_units(zero, zero, left, top),
        true,
        true,
    );
    boxes.Edge(
        [TopLeft, TopCenter, TopRight],
        PhysicalRect::from_units(margins.left, zero, width, top),
        true,
        false,
    );
    boxes.Corner(
        TopRightCorner,
        PhysicalRect::from_units(x, zero, right, top),
        true,
        false,
    );
    boxes.Edge(
        [RightTop, RightMiddle, RightBottom],
        PhysicalRect::from_units(x, margins.top, right, height),
        false,
        false,
    );
    boxes.Corner(
        BottomRightCorner,
        PhysicalRect::from_units(x, y, right, bottom),
        false,
        false,
    );
    boxes.Edge(
        [BottomLeft, BottomCenter, BottomRight],
        PhysicalRect::from_units(margins.left, y, width, bottom),
        true,
        true,
    );
    boxes.Corner(
        BottomLeftCorner,
        PhysicalRect::from_units(zero, y, left, bottom),
        false,
        true,
    );
    boxes.Edge(
        [LeftTop, LeftMiddle, LeftBottom],
        PhysicalRect::from_units(zero, margins.top, left, height),
        false,
        true,
    );
}

struct MarginBoxes<'a> {
    page: &'a mut BoxFragmentBuilder,
    view: *mut LayoutView,
    safe_inset: LayoutUnit,
    styles: &'a PageMarginsStyle,
    counters: &'a mut PageCounters,
    converter: WritingModeConverter,
}

impl MarginBoxes<'_> {
    // 471-533. Anonymous children must use the active inline factory and
    // the owning box's pseudo style, with no invented DOM text node.
    fn CreateNode(&mut self, slot: PageMarginSlot) -> Option<BlockNode> {
        let style = self.styles.Get(slot)?;
        let mut content = style.GetContentData();
        let mut owner = None;
        let mut quote_depth = 0;
        while let Some(pointer) = content {
            let item = unsafe { &*pointer };
            content = item.Next();
            if item.IsAlt() || item.IsNone() {
                continue;
            }
            if !item.IsText() && !item.IsCounter() && !item.IsQuote() && !item.IsImage() {
                continue;
            }
            let block = *owner.get_or_insert_with(|| {
                unsafe { &mut *self.view }.CreateAnonymousPageLayoutObject(style)
            });
            let parent = unsafe { &*block };
            let style = parent.StyleRef();
            let objects = unsafe { &*parent.FactorySet() };
            let child = if item.IsImage() {
                let image = unsafe { &*pointer.cast::<ImageContentData>() };
                parent.CreateAnonymousContentImage(image)
            } else if item.IsQuote() {
                let kind = unsafe { &*pointer.cast::<QuoteContentData>() }.Quote();
                objects.Inline().CreateQuote(kind).cast()
            } else {
                let empty;
                let (text, counter) = if item.IsText() {
                    (
                        unsafe { &*pointer.cast::<TextContentData>() }.GetText(),
                        None,
                    )
                } else {
                    empty = String::from("");
                    let counter = CounterCreation {
                        content: unsafe { &*pointer.cast::<CounterContentData>() },
                        view: unsafe { &*self.view },
                    };
                    (&empty, Some(counter))
                };
                let creation = LayoutObjectCreation {
                    node: None,
                    kind: NodeKind::kText,
                    style_generated: true,
                    text,
                    first_letter: None,
                    counter,
                    parent: block.cast(),
                };
                objects.Inline().Create(&creation, style)
            };
            let object =
                unsafe { child.as_mut() }.expect("generated page content requires a layout object");
            if !item.IsImage() {
                object.SetInputOwnerForAnonymous(parent);
                object.SetPseudoElementStyle(parent);
            }
            if parent.IsChildAllowed(child, style) {
                unsafe { &mut *block }.AddChild(child, null_mut());
                if item.IsQuote() {
                    let quote =
                        unsafe { &mut *child.cast::<layout_base::layout_quote::LayoutQuote>() };
                    quote.SetDepth(quote_depth);
                    quote.UpdateText();
                    quote_depth = quote.GetNextDepth();
                } else if item.IsCounter() {
                    let object = DynamicTo::<LayoutCounter>(child) as *mut LayoutCounter;
                    let counter = unsafe { object.as_mut() }
                        .expect("counter creation requires a LayoutCounter");
                    let values = self.counters.GetCounterValues(
                        counter.Identifier(),
                        self.page.Style(),
                        style,
                    );
                    counter.UpdateCounter(values);
                }
            } else {
                object.Destroy();
            }
        }
        let block = owner?;
        (!unsafe { &*block }.FirstChild().is_null()).then(|| BlockNode::new(block.cast()))
    }

    // 386-416. Corners stretch independently in both axes.
    fn Corner(&mut self, slot: PageMarginSlot, rect: PhysicalRect, top: bool, left: bool) {
        if let Some(node) = self.CreateNode(slot) {
            self.Place(
                &node,
                rect,
                PhysicalBoxSides::new(top, !left, !top, left),
                None,
            );
        }
    }

    // 417-469. Size all three along the edge before placing any of them.
    fn Edge(
        &mut self,
        slots: [PageMarginSlot; 3],
        rect: PhysicalRect,
        horizontal: bool,
        reverse: bool,
    ) {
        let nodes = slots.map(|slot| self.CreateNode(slot));
        if nodes.iter().all(Option::is_none) {
            return;
        }
        let sizes = EdgeSizes(
            self.page.GetConstraintSpace(),
            &nodes,
            rect.size,
            horizontal,
        );
        let sides = PhysicalBoxSides::new(
            horizontal && !reverse,
            !horizontal && !reverse,
            horizontal && reverse,
            !horizontal && reverse,
        );
        for i in if reverse { [2, 1, 0] } else { [0, 1, 2] } {
            if let Some(node) = &nodes[i] {
                self.Place(node, rect, sides, Some((i, sizes[i])));
            }
        }
    }

    // 781-849,883-908. An edge fixes only its main axis. The other axis
    // and both corner axes pass through ordinary block sizing.
    fn Place(
        &mut self,
        node: &BlockNode,
        rect: PhysicalRect,
        sides: PhysicalBoxSides,
        edge: Option<(usize, LayoutUnit)>,
    ) {
        let style = node.Style();
        let parent = self.page.GetConstraintSpace();
        let mut builder = ConstraintSpaceBuilder::new(parent, style.GetWritingDirection(), true);
        let mut available = self.converter.ToLogicalSize(rect.size);
        let horizontal = sides.top || sides.bottom;
        if let Some((_, length)) = edge {
            if horizontal == self.converter.GetWritingDirection().IsHorizontal() {
                available.inline_size = length;
                builder.SetIsFixedInlineSize(true);
            } else {
                available.block_size = length;
                builder.SetIsFixedBlockSize(true);
            }
        }
        builder.SetAvailableSize(available);
        builder.SetInlineAutoBehavior(AutoSizeBehavior::kStretchImplicit);
        builder.SetBlockAutoBehavior(AutoSizeBehavior::kStretchImplicit);
        builder.SetDecorationPercentageResolutionType(
            DecorationPercentageResolutionType::kContainingBlockSize,
        );
        builder.SetPaperEdgeAdjacentSides(sides.ToLogical(self.converter.GetWritingDirection()));
        builder.SetSafePrintableInset(self.safe_inset);
        builder.SetIsPaintedAtomically(true);
        let space = builder.ToConstraintSpace();
        let result = unsafe { &*node.Layout(&space, null(), null(), null()) };
        assert_eq!(result.Status(), EStatus::kSuccess);
        let size = result.GetPhysicalFragment().Size();
        let margins = ResolveMargins(style, rect, size, sides, space.SafePrintableInset());
        let mut offset = rect.offset + margins.Offset();
        if let Some((position, _)) = edge {
            let space = if horizontal {
                rect.size.width - (size.width + margins.HorizontalSum())
            } else {
                rect.size.height - (size.height + margins.VerticalSum())
            };
            let shift = match position {
                0 => LayoutUnit::default(),
                1 => space / 2,
                _ => space,
            };
            if horizontal {
                offset.left += shift;
            } else {
                offset.top += shift;
            }
        }
        self.page
            .AddResultAtOffset(result, self.converter.ToLogicalOffset(offset, size));
    }
}

// 58-96,851-881. Only sides facing a paper edge resolve auto margins.
// Any remaining inequality adjusts the margin facing away from the center.
fn ResolveMargins(
    style: &ComputedStyle,
    rect: PhysicalRect,
    size: foundation::PhysicalSize,
    sides: PhysicalBoxSides,
    safe_inset: LayoutUnit,
) -> PhysicalBoxStrut {
    let mut margins = ComputePhysicalMarginsForSize(style, rect.size);
    let resolve = |start_length: &Length,
                   end_length: &Length,
                   space: LayoutUnit,
                   at_start: bool,
                   start: &mut LayoutUnit,
                   end: &mut LayoutUnit| {
        ResolveAutoMargins(
            start_length,
            end_length,
            (space - *start - *end).ClampNegativeToZero(),
            start,
            end,
        );
        let remaining = space - *start - *end;
        let (edge, opposite) = if at_start { (start, end) } else { (end, start) };
        if remaining != LayoutUnit::default() {
            *edge += remaining;
        } else if safe_inset > LayoutUnit::default()
            && style.GetPageMarginSafety() != EPageMarginSafety::kNone
            && start_length.IsAuto()
            && end_length.IsAuto()
            && *edge < safe_inset
        {
            // page_container_layout_algorithm.cc:45-95. Move a centered
            // box inward only as far as its opposite auto margin allows.
            let shift = (safe_inset - *edge).min(*opposite);
            *edge += shift;
            *opposite -= shift;
        }
    };
    if sides.top || sides.bottom {
        resolve(
            style.MarginTop(),
            style.MarginBottom(),
            rect.size.height - size.height,
            sides.top,
            &mut margins.top,
            &mut margins.bottom,
        );
    }
    if sides.left || sides.right {
        resolve(
            style.MarginLeft(),
            style.MarginRight(),
            rect.size.width - size.width,
            sides.left,
            &mut margins.left,
            &mut margins.right,
        );
    }
    margins
}
