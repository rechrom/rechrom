//! Align a pending outside marker with accepted block or column content.
//! Blink core/layout/list/unpositioned_list_marker.cc:55-202.
use foundation::{LayoutUnit, RuntimeEnabledFeatures, TextDirection, To};
use layout_base::{
    box_fragment_builder::BoxFragmentBuilder,
    internal::{layout_object::LayoutObject, layout_object_factory_set::OutsideMarkerPlacement},
    layout_result::LayoutResult,
    logical_box_fragment::LogicalBoxFragment,
    physical_box_fragment::PhysicalBoxFragment,
    physical_fragment::PhysicalFragment,
    physical_line_box_fragment::PhysicalLineBoxFragment,
};
use layout_geometry::geometry::{
    bfc_offset::BfcOffset, box_strut::LineBoxStrut, logical_offset::LogicalOffset,
};

pub(super) fn ContentAlignmentBaseline(
    direction: foundation::WritingDirectionMode,
    content: &PhysicalFragment,
) -> Option<LayoutUnit> {
    if content.IsLineBox() {
        let line = unsafe { &*To::<PhysicalLineBoxFragment>(content as *const _) };
        if line.IsEmptyLineBox() && !line.GetBreakToken().is_null() {
            return None;
        }
        return Some(line.Metrics().ascent);
    }
    let child = unsafe { &*To::<PhysicalBoxFragment>(content as *const _) };
    LogicalBoxFragment::new(direction, child).FirstBaseline()
}

pub(super) fn Position(
    marker: &LayoutObject,
    result: &LayoutResult,
    builder: &mut BoxFragmentBuilder,
    placement: OutsideMarkerPlacement<'_>,
) {
    let physical = unsafe { &*To::<PhysicalBoxFragment>(result.GetPhysicalFragment() as *const _) };
    let space = builder.GetConstraintSpace();
    let fragment = LogicalBoxFragment::new(space.GetWritingDirection(), physical);
    let size = fragment.Size();
    let inline_offset = marker
        .ListLayout()
        .OutsideMarkerInlineOffset(marker, size.inline_size);
    let mut offset = LogicalOffset::new(inline_offset, LayoutUnit::default());
    match placement {
        OutsideMarkerPlacement::Aligned {
            content_baseline,
            block_offset,
        } => {
            offset.block_offset = *block_offset;
            let metrics = fragment
                .BaselineMetrics(&LineBoxStrut::default(), builder.Style().GetFontBaseline());
            let adjust = content_baseline - metrics.ascent;
            if adjust >= LayoutUnit::default()
                || (builder.ShouldTextBoxTrimNodeStart()
                    && RuntimeEnabledFeatures::TextBoxTrimForNestedListEnabled())
            {
                offset.block_offset += adjust;
            } else {
                *block_offset -= adjust;
            }
            offset.inline_offset += IntrudedFloatOffset(marker, builder, offset.block_offset);
            if let Some(items) = unsafe { builder.ItemsBuilder().as_mut() } {
                items.AddListMarker(physical, offset);
            } else {
                builder.AddResultAtOffset(result, offset);
            }
        }
        OutsideMarkerPlacement::WithoutLineBoxes {
            intrinsic_block_size,
        } => {
            debug_assert!(builder.ItemsBuilder().is_null());
            builder.AddResultAtOffset(result, offset);
            if builder.BfcBlockOffset().is_some() {
                *intrinsic_block_size = size.block_size.max(*intrinsic_block_size);
                builder.SetIntrinsicBlockSize(*intrinsic_block_size);
                builder.SetFragmentsTotalBlockSize(size.block_size.max(builder.Size().block_size));
            }
        }
    }
}

fn IntrudedFloatOffset(
    marker: &LayoutObject,
    builder: &BoxFragmentBuilder,
    marker_block_offset: LayoutUnit,
) -> LayoutUnit {
    let Some(bfc_block_offset) = builder.BfcBlockOffset() else {
        return LayoutUnit::default();
    };
    let origin = BfcOffset::new(
        builder.BfcLineOffset() + builder.BorderScrollbarPadding().inline_start,
        *bfc_block_offset + marker_block_offset,
    );
    let available = builder.ChildAvailableSize().inline_size;
    let direction = marker.StyleRef().Direction();
    let opportunity = builder
        .GetConstraintSpace()
        .GetExclusionSpace()
        .FindLayoutOpportunityDefault(&origin, available, direction);
    if direction == TextDirection::kLtr {
        if opportunity.rect.LineStartOffset() > origin.line_offset {
            return opportunity.rect.LineStartOffset() - origin.line_offset;
        }
    } else if opportunity.rect.LineEndOffset() < origin.line_offset + available {
        return origin.line_offset + available - opportunity.rect.LineEndOffset();
    }
    LayoutUnit::default()
}
