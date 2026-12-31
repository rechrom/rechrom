#![allow(non_snake_case)]

use foundation::{IsLtr, LayoutUnit};
use foundation::{MinimumValueForLength};
use layout_base::internal::exclusions::exclusion_space::ExclusionSpace;
use layout_base::internal::length_utils::LineOffsetForTextAlign;
use layout_geometry::geometry::bfc_offset::BfcOffset;
use layout_style::style::computed_style::ComputedStyle;

// cpp: layoutng_block/block_layout_utils.h:20-26
// cpp: layoutng_block/block_layout_utils.cc:28-69
pub fn CalculateOutOfFlowStaticInlineLevelOffset(
    container_style: &ComputedStyle,
    origin_bfc_offset: &BfcOffset,
    exclusion_space: &ExclusionSpace,
    child_available_inline_size: LayoutUnit,
) -> LayoutUnit {
    let direction = container_style.Direction();
    let opportunity = exclusion_space.FindLayoutOpportunityDefault(
        origin_bfc_offset,
        child_available_inline_size,
        direction,
    );
    let child_line_offset = if IsLtr(direction) {
        opportunity.rect.LineStartOffset()
    } else {
        opportunity.rect.LineEndOffset()
    };
    let relative_line_offset = child_line_offset - origin_bfc_offset.line_offset;
    // The out-of-flow child has zero inline size for this conversion.
    let mut inline_offset = if IsLtr(direction) {
        relative_line_offset
    } else {
        child_available_inline_size - relative_line_offset
    };
    let line_offset = LineOffsetForTextAlign(
        container_style.GetTextAlign(),
        direction,
        opportunity.rect.InlineSize(),
    );
    if IsLtr(direction) {
        inline_offset += line_offset;
    } else {
        inline_offset += opportunity.rect.InlineSize() - line_offset;
    }
    let text_indent = container_style.TextIndent();
    if !text_indent.IsZero() && !container_style.IsTextIndentHanging() {
        inline_offset += MinimumValueForLength(text_indent, child_available_inline_size);
    }
    inline_offset
}
