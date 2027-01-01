//! Blink core/layout/mathml/math_padded_layout_algorithm.cc:20-127.
//! Width is a CSS presentation hint. The other attributes independently
//! set the box metrics and the position of its anonymous math row.
use crate::{
    algorithm::Base,
    child::{self, Child, Target},
};
use foundation::{LayoutUnit, ValueForLength};
use layout_base::internal::{
    block_node::BlockNode, constraint_space::LayoutResultCacheSlot,
    length_utils::CalculateMinMaxSizesIgnoringChildren, min_max_sizes::MinMaxSizesResult,
};
use layout_geometry::geometry::logical_offset::LogicalOffset;

fn Content(base: &Base) -> Option<BlockNode> {
    let mut children = child::Children(base.Node());
    let row = children.next()?;
    debug_assert!(row.IsAnonymous() && !row.IsOutOfFlowPositioned());
    debug_assert!(children.next().is_none());
    Some(row)
}

// lspace moves the row without increasing its intrinsic contribution.
pub(super) fn Measure(base: &Base) -> MinMaxSizesResult {
    let edges = base.BorderScrollbarPadding();
    if let Some(result) = CalculateMinMaxSizesIgnoringChildren(base.Node(), edges) {
        return result;
    }
    let content = Content(base)
        .map(|row| child::Measure(base, &row))
        .unwrap_or_default();
    let mut sizes = content.sizes;
    sizes += edges.InlineSum();
    MinMaxSizesResult::new(sizes, content.depends_on_block_constraints)
}

pub(super) fn Layout(base: &mut Base) -> (LayoutUnit, LayoutUnit) {
    let content = Content(base).map(|row| {
        Child::LayoutWithBaseline(
            base,
            &row,
            LayoutResultCacheSlot::kLayout,
            Target::None,
            |fragment| fragment.FirstBaseline().unwrap_or(fragment.BlockSize()),
        )
    });
    let (content_ascent, content_descent) = content
        .as_ref()
        .map(|row| (row.ascent, row.Descent()))
        .unwrap_or_default();
    let style = base.Style();
    let edges = base.BorderScrollbarPadding();
    let height = style.GetMathBaseline();
    let depth = style.GetMathPaddedDepth();
    let ascent = edges.block_start
        + if height.IsAuto() {
            content_ascent
        } else {
            ValueForLength(height, content_ascent).ClampNegativeToZero()
        };
    let descent = edges.block_end
        + if depth.IsAuto() {
            content_descent
        } else {
            ValueForLength(depth, content_descent).ClampNegativeToZero()
        };
    if let Some(row) = content {
        let lspace = ValueForLength(style.GetMathLSpace(), LayoutUnit::new()).ClampNegativeToZero();
        let voffset = ValueForLength(style.GetMathPaddedVOffset(), LayoutUnit::new());
        let offset = LogicalOffset::new(
            edges.inline_start + lspace,
            ascent - content_ascent - voffset,
        );
        row.Place(base, offset);
    }
    (ascent, ascent + descent)
}
