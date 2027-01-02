// Copyright 2024 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
//
// Source: Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// third_party/blink/renderer/core/layout/{pagination_utils,
// paginated_root_layout_algorithm,page_container_layout_algorithm,
// page_border_box_layout_algorithm}.cc.
use foundation::{LayoutUnit, PhysicalSize, WritingMode};
use layout_base::internal::{
    block_node::BlockNode,
    constraint_space::{AutoSizeBehavior, DecorationPercentageResolutionType},
    constraint_space_builder::ConstraintSpaceBuilder,
    layout_input::{PrintParams, PrintScalingOption},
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
    logical_size::{LogicalSize, ToLogicalSize},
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

// pagination_utils.cc:39-43. The parent viewport has whole-pixel
// dimensions. Paper fitting needs the printer's original precision.
fn PageBoxDefaultSize(print: &PrintParams) -> PhysicalSize {
    let size = print.default_page_size;
    PhysicalSize::new(
        LayoutUnit::FromFloatRound(size.width as f32),
        LayoutUnit::FromFloatRound(size.height as f32),
    )
}

// pagination_utils.cc:83-123. Resolve the CSS layout size before fitting.
fn DesiredPageContainingBlockSize(mut size: PhysicalSize, style: &ComputedStyle) -> LogicalSize {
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

// pagination_utils.cc:44-68,284-335. Source and paper use the page's
// writing direction. A square source preserves the device orientation.
#[derive(Clone, Copy)]
struct PageFit {
    paper: LogicalSize,
    scale: f32,
}

impl PageFit {
    fn new(mode: PrintScalingOption, mut paper: LogicalSize, source: LogicalSize) -> Self {
        if mode == PrintScalingOption::kSourceSize {
            return Self {
                paper: source,
                scale: 1.,
            };
        }
        if source.inline_size != source.block_size
            && (paper.inline_size > paper.block_size) != (source.inline_size > source.block_size)
        {
            std::mem::swap(&mut paper.inline_size, &mut paper.block_size);
        }
        let scale = if source.inline_size <= LayoutUnit::default()
            || source.block_size <= LayoutUnit::default()
        {
            1.
        } else {
            1_f32
                .min(paper.inline_size.ToFloat() / source.inline_size.ToFloat())
                .min(paper.block_size.ToFloat() / source.block_size.ToFloat())
        };
        Self { paper, scale }
    }

    // page_container_layout_algorithm.cc:25-43. Snap the final destination
    // once, after shrinking and centering the whole source margin box.
    fn SnappedBorderBox(self, size: LogicalSize, margins: BoxStrut) -> LogicalRect {
        let source = size + margins;
        let offset = |edge: LayoutUnit, paper: LayoutUnit, length: LayoutUnit| {
            if self.scale == 1. && paper == length {
                return LayoutUnit::from_signed(edge.Round());
            }
            let value = LayoutUnit::from_f32(
                edge.ToFloat() * self.scale
                    + (paper.ToFloat() - length.ToFloat() * self.scale) / 2.,
            );
            LayoutUnit::from_signed(value.Round())
        };
        LogicalRect::new(
            LogicalOffset::new(
                offset(
                    margins.inline_start,
                    self.paper.inline_size,
                    source.inline_size,
                ),
                offset(
                    margins.block_start,
                    self.paper.block_size,
                    source.block_size,
                ),
            ),
            RoundUp(if self.scale == 1. {
                size
            } else {
                size * self.scale
            }),
        )
    }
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

/// The sheet and border use page axes. The content area uses document axes.
pub struct PageGeometry {
    pub container: FragmentGeometry,
    pub border: FragmentGeometry,
    pub margins: PhysicalBoxStrut,
    pub offset: LogicalOffset,
    pub area: LogicalSize,
    pub target_scale: f32,
    pub safe_inset: LayoutUnit,
    /// False if the author style left less than one CSS pixel for content.
    pub use_page_style: bool,
}

impl PageGeometry {
    pub(super) fn DefaultSheet(
        document_mode: WritingMode,
        print: &PrintParams,
        safe_inset: LayoutUnit,
    ) -> Self {
        let size = ToLogicalSize(PageBoxDefaultSize(print), document_mode);
        let border = FragmentGeometry {
            border_box_size: size,
            ..Default::default()
        };
        Self {
            container: border.clone(),
            border,
            offset: LogicalOffset::default(),
            margins: PhysicalBoxStrut::default(),
            area: RoundUp(size),
            target_scale: 1.,
            safe_inset,
            use_page_style: false,
        }
    }

    // paginated_root_layout_algorithm.cc:228-269 and
    // page_container_layout_algorithm.cc:167-205. The outer sheet
    // includes its margins. Only the inner box uses the hardware inset.
    pub(super) fn Resolve(
        document_mode: WritingMode,
        node: &BlockNode,
        safe_inset: LayoutUnit,
        print: &PrintParams,
    ) -> Option<Self> {
        let style = node.Style();
        let mode = print.print_scaling_option;
        let default_size = PageBoxDefaultSize(print);
        let paper = ToLogicalSize(default_size, style.GetWritingMode());
        let available = DesiredPageContainingBlockSize(default_size, style);
        let (mut border, mut margins) =
            ResolvePageBoxGeometry(node, available, LayoutUnit::default());
        // pagination_utils.cc:256-296. The container's size and the scale
        // used when printing its contents come from the outer page.
        let container_fit = PageFit::new(mode, paper, border.border_box_size + margins);
        let sheet = container_fit.paper;
        let mut destination = container_fit;
        if safe_inset > LayoutUnit::default()
            && style.GetPageMarginSafety() != EPageMarginSafety::kNone
        {
            // page_container_layout_algorithm.cc:175-203. Shrinking the
            // source can make a safe margin too small on paper. Recompute
            // once with the physical inset converted back to source units.
            let resolve = |inset| {
                let (border, margins) = ResolvePageBoxGeometry(node, available, inset);
                let fit = PageFit::new(mode, paper, border.border_box_size + margins);
                (border, margins, fit)
            };
            (border, margins, destination) = resolve(safe_inset);
            if destination.scale < 1. {
                let inset = LayoutUnit::FromFloatCeil(safe_inset.ToFloat() / destination.scale);
                (border, margins, destination) = resolve(inset);
            }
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
        let snapped = destination.SnappedBorderBox(size, margins);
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
            target_scale: container_fit.scale,
            safe_inset,
            use_page_style: true,
            border,
            margins: margins.ConvertToPhysical(style.GetWritingDirection()),
            offset,
            area: ToLogicalSize(converter.ToPhysicalSize(RoundUp(area)), document_mode),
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
