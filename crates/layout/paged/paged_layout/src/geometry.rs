// Copyright 2024 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
//
// Source: Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// third_party/blink/renderer/core/layout/{pagination_utils,
// paginated_root_layout_algorithm,page_container_layout_algorithm,
// page_border_box_layout_algorithm}.cc.
use foundation::{LayoutUnit, PhysicalSize};
use layout_base::internal::{
    block_node::BlockNode,
    constraint_space::{AutoSizeBehavior, ConstraintSpace, DecorationPercentageResolutionType},
    constraint_space_builder::ConstraintSpaceBuilder,
    layout_input::PrintParams,
    length_utils::{
        CalculateInitialFragmentGeometry, ComputeMarginsForSelf, ResolveAutoMarginsForStrut,
    },
};
use layout_geometry::geometry::{
    box_sides::LogicalBoxSides,
    box_strut::{BoxStrut, PhysicalBoxStrut},
    fragment_geometry::FragmentGeometry,
    logical_offset::LogicalOffset,
    logical_rect::LogicalRect,
    logical_size::{LogicalSize, ToLogicalSize, ToPhysicalSize},
    writing_mode_converter::WritingModeConverter,
};
use layout_style::style::{computed_style::ComputedStyle, page_size_type::PageSizeType};
use std::ptr::null;
use style_values::EPageMarginSafety;

// pagination_utils.cc:127-148. This is a single distance from all
// edges, measured on the default paper even when CSS changes the size.
pub(super) fn CalculateSafePrintableInset(params: &PrintParams) -> LayoutUnit {
    if params.pages_per_sheet > 1 {
        // The print backend will inset the group of pages together.
        return LayoutUnit::default();
    }
    let sheet = params.default_page_size;
    let area = params.printable_area;
    LayoutUnit::from_f32(
        area.x()
            .max(area.y())
            .max(sheet.width as f32 - area.right())
            .max(sheet.height as f32 - area.bottom()),
    )
}

// pagination_utils.cc:83-123. The host supplies the default physical
// sheet. Source-size printing honors the requested size without fitting.
fn DesiredPageContainingBlockSize(parent: &ConstraintSpace, style: &ComputedStyle) -> LogicalSize {
    let mut size = ToPhysicalSize(parent.AvailableSize(), parent.GetWritingMode());
    match style.GetPageSizeType() {
        PageSizeType::kFixed => size = PhysicalSize::FromSizeFRound(style.PageSize()),
        PageSizeType::kPortrait if size.width > size.height => {
            std::mem::swap(&mut size.width, &mut size.height)
        }
        PageSizeType::kLandscape if size.width < size.height => {
            std::mem::swap(&mut size.width, &mut size.height)
        }
        _ => (),
    }
    ToLogicalSize(size, style.GetWritingMode())
}

pub(super) fn PageBoxSpace(style: &ComputedStyle, size: LogicalSize) -> ConstraintSpaceBuilder {
    let mut builder = ConstraintSpaceBuilder::new_without_parent_space(
        style.GetWritingMode(),
        style.GetWritingDirection(),
        true,
        true,
        false,
    );
    builder.SetAvailableSize(size);
    builder.SetPercentageResolutionSize(size);
    builder.SetInlineAutoBehavior(AutoSizeBehavior::kStretchImplicit);
    builder.SetBlockAutoBehavior(AutoSizeBehavior::kStretchImplicit);
    builder.SetDecorationPercentageResolutionType(
        DecorationPercentageResolutionType::kContainingBlockSize,
    );
    builder
}

// pagination_utils.cc:150-206. The same sizing and auto-margin rules
// apply to the container and to the page border box.
fn ResolvePageBoxGeometry(
    node: &BlockNode,
    available: LogicalSize,
    safe_inset: LayoutUnit,
) -> (FragmentGeometry, BoxStrut) {
    let style = node.Style();
    let mut builder = PageBoxSpace(style, available);
    builder.SetSafePrintableInset(safe_inset);
    builder.SetPaperEdgeAdjacentSides(LogicalBoxSides::with_value(true));
    let space = builder.ToConstraintSpace();
    let border = CalculateInitialFragmentGeometry(&space, node, null(), false);
    let mut margins = ComputeMarginsForSelf(&space, style);
    let size = border.border_box_size;
    ResolveAutoMarginsForStrut(
        style.MarginInlineStart(),
        style.MarginInlineEnd(),
        style.MarginBlockStart(),
        style.MarginBlockEnd(),
        available.inline_size - (size.inline_size + margins.InlineSum()),
        available.block_size - (size.block_size + margins.BlockSum()),
        &mut margins,
    );
    (border, margins)
}

pub(super) struct PageGeometry {
    // The first two boxes use page axes. The area follows document axes.
    pub container: FragmentGeometry,
    pub border: FragmentGeometry,
    pub margins: PhysicalBoxStrut,
    pub offset: LogicalOffset,
    pub area: LogicalSize,
}

impl PageGeometry {
    pub fn DefaultSheet(size: LogicalSize) -> Self {
        let border = FragmentGeometry {
            border_box_size: size,
            ..Default::default()
        };
        Self {
            container: border.clone(),
            border,
            offset: LogicalOffset::default(),
            margins: PhysicalBoxStrut::default(),
            area: size,
        }
    }

    // paginated_root_layout_algorithm.cc:228-269 and
    // page_container_layout_algorithm.cc:167-205. The outer sheet
    // includes its margins. Only the inner box uses the hardware inset.
    pub fn Resolve(
        parent: &ConstraintSpace,
        node: &BlockNode,
        safe_inset: LayoutUnit,
    ) -> Option<Self> {
        let style = node.Style();
        let available = DesiredPageContainingBlockSize(parent, style);
        let (mut border, mut margins) =
            ResolvePageBoxGeometry(node, available, LayoutUnit::default());
        let mut sheet = border.border_box_size;
        sheet.Expand(margins.InlineSum(), margins.BlockSum());
        if safe_inset > LayoutUnit::default()
            && style.GetPageMarginSafety() != EPageMarginSafety::kNone
        {
            (border, margins) = ResolvePageBoxGeometry(node, available, safe_inset);
        }
        let size = border.border_box_size;
        let mut area = border.border_box_size;
        let decoration = border.border + border.padding;
        area.Shrink(decoration.InlineSum(), decoration.BlockSum());
        let unit = LayoutUnit::from_signed(1);
        if area.inline_size < unit || area.block_size < unit {
            return None;
        }
        // page_container_layout_algorithm.cc:25-43,205-225. Snap the
        // destination, then recover the offset for the unrounded fragment.
        let converter = WritingModeConverter::from_logical_size(style.GetWritingDirection(), sheet);
        let snapped = LogicalRect::new(
            LogicalOffset::new(
                LayoutUnit::from_signed(margins.inline_start.Round()),
                LayoutUnit::from_signed(margins.block_start.Round()),
            ),
            RoundUp(size),
        );
        let target = converter.ToPhysicalRect(snapped);
        let offset = converter.ToLogicalOffset(target.offset, converter.ToPhysicalSize(size));
        // page_container_layout_algorithm.cc:231-237. Account for the
        // space left at the paper edges after snapping the border box.
        margins.Intersect(&BoxStrut::from_size_and_inner(&sheet, &snapped));
        Some(Self {
            container: FragmentGeometry {
                border_box_size: sheet,
                ..Default::default()
            },
            border,
            margins: margins.ConvertToPhysical(style.GetWritingDirection()),
            offset,
            area: ToLogicalSize(
                converter.ToPhysicalSize(RoundUp(area)),
                parent.GetWritingMode(),
            ),
        })
    }
}

// page_border_box_layout_algorithm.cc:66-85. A fractional page boundary
// must not push a box that fits on this page onto the following one.
fn RoundUp(size: LogicalSize) -> LogicalSize {
    LogicalSize::new(
        LayoutUnit::from_signed(size.inline_size.Ceil()),
        LayoutUnit::from_signed(size.block_size.Ceil()),
    )
}
