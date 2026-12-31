//! Cell constraints and baseline accumulation shared by table measurement and row layout.
#![allow(non_snake_case)]
use crate::internal::block_node::BlockNode;
use foundation::Vector;

// cpp: layoutng_table/table_layout_utils.h:140-160
#[derive(Default)]
pub struct RowBaselineTabulator {
    max_cell_ascent: Option<foundation::LayoutUnit>,
    max_cell_descent: Option<foundation::LayoutUnit>,
    max_cell_baseline_depends_on_percentage_block_descendant: bool,
    fallback_cell_descent: Option<foundation::LayoutUnit>,
    fallback_cell_depends_on_percentage_block_descendant: bool,
}
impl RowBaselineTabulator {
    // cpp: layoutng_table/table_layout_utils.cc:1680-1714
    pub fn ProcessCell(
        &mut self,
        fragment: &crate::logical_box_fragment::LogicalBoxFragment<'_>,
        align: crate::internal::layout_alignment_utils::BlockContentAlignment,
        rowspanned: bool,
        percentage_descendant: bool,
    ) {
        use crate::internal::layout_alignment_utils::BlockContentAlignment;
        use foundation::LayoutUnit;
        if align == BlockContentAlignment::kBaseline
            && fragment.HasDescendantsForTablePart()
            && fragment.FirstBaseline().is_some()
        {
            self.max_cell_baseline_depends_on_percentage_block_descendant |= percentage_descendant;
            let baseline = fragment.FirstBaseline().unwrap();
            self.max_cell_ascent = Some(std::cmp::max(
                self.max_cell_ascent.unwrap_or(LayoutUnit::Min()),
                baseline,
            ));
            if rowspanned {
                self.max_cell_descent.get_or_insert(LayoutUnit::default());
            } else {
                self.max_cell_descent = Some(std::cmp::max(
                    self.max_cell_descent.unwrap_or(LayoutUnit::Min()),
                    fragment.BlockSize() - baseline,
                ));
            }
        }
        if self.max_cell_ascent.is_none() {
            self.fallback_cell_depends_on_percentage_block_descendant |= percentage_descendant;
            self.fallback_cell_descent = Some(std::cmp::min(
                self.fallback_cell_descent.unwrap_or(LayoutUnit::Max()),
                fragment.Padding().block_end + fragment.Borders().block_end,
            ));
        }
    }
    // cpp: layoutng_table/table_layout_utils.cc:1716-1723
    pub fn ComputeRowBlockSize(
        &self,
        max_cell_block_size: foundation::LayoutUnit,
    ) -> foundation::LayoutUnit {
        if let Some(ascent) = self.max_cell_ascent {
            std::cmp::max(max_cell_block_size, ascent + self.max_cell_descent.unwrap())
        } else {
            max_cell_block_size
        }
    }
    // cpp: layoutng_table/table_layout_utils.cc:1725-1733
    pub fn ComputeBaseline(
        &self,
        row_block_size: foundation::LayoutUnit,
    ) -> foundation::LayoutUnit {
        if let Some(ascent) = self.max_cell_ascent {
            ascent
        } else if let Some(descent) = self.fallback_cell_descent {
            (row_block_size - descent).ClampNegativeToZero()
        } else {
            foundation::LayoutUnit::default()
        }
    }
    // cpp: layoutng_table/table_layout_utils.cc:1735-1741
    pub fn BaselineDependsOnPercentageBlockDescendant(&self) -> bool {
        if self.max_cell_ascent.is_some() {
            self.max_cell_baseline_depends_on_percentage_block_descendant
        } else if self.fallback_cell_descent.is_some() {
            self.fallback_cell_depends_on_percentage_block_descendant
        } else {
            false
        }
    }
}

// cpp: layoutng_table/table_layout_utils.cc:1363-1424
pub fn SetupTableCellConstraintSpaceBuilder(
    table_direction: foundation::WritingDirectionMode,
    cell: &BlockNode,
    borders: &layout_geometry::geometry::box_strut::BoxStrut,
    locations: &Vector<crate::internal::table_column_location::TableColumnLocation>,
    block_size: foundation::LayoutUnit,
    percentage_inline_size: foundation::LayoutUnit,
    baseline: Option<foundation::LayoutUnit>,
    start: u32,
    initial_indefinite: bool,
    table_size_specified: bool,
    collapsed: bool,
    cache: crate::internal::constraint_space::LayoutResultCacheSlot,
    builder: &mut crate::internal::constraint_space_builder::ConstraintSpaceBuilder,
) {
    use foundation::{kIndefiniteSize, IsParallelWritingMode};
    use layout_geometry::geometry::logical_size::LogicalSize;
    use style_values::EEmptyCells;
    let style = cell.Style();
    let object = unsafe { &*cell.GetLayoutBox() };
    let end = std::cmp::min(
        start + object.ObjectEngines().Table().ColSpan(object) - 1,
        locations.len() as u32 - 1,
    ) as usize;
    let inline_size =
        locations[end].offset + locations[end].size - locations[start as usize].offset;
    let hidden = locations[start as usize..=end]
        .iter()
        .all(|v| v.is_collapsed);
    builder.SetIsTableCell(true);
    if !IsParallelWritingMode(table_direction.GetWritingMode(), style.GetWritingMode()) {
        let icb = cell.InitialContainingBlockSize();
        builder.SetOrthogonalFallbackInlineSize(if table_direction.IsHorizontal() {
            icb.height
        } else {
            icb.width
        });
    }
    builder.SetAvailableSize(LogicalSize::new(inline_size, block_size));
    builder.SetIsFixedInlineSize(true);
    if block_size != kIndefiniteSize {
        builder.SetIsFixedBlockSize(true);
    }
    builder.SetIsInitialBlockSizeIndefinite(initial_indefinite);
    builder.SetPercentageResolutionSize(LogicalSize::new(percentage_inline_size, kIndefiniteSize));
    builder.SetTableCellBorders(borders, style.GetWritingDirection(), table_direction);
    builder.SetTableCellAlignmentBaseline(baseline);
    builder.SetTableCellColumnIndex(start);
    builder
        .SetIsRestrictedBlockSizeTableCell(table_size_specified || style.LogicalHeight().IsFixed());
    builder.SetIsHiddenForPaint(hidden);
    builder.SetIsTableCellWithCollapsedBorders(collapsed);
    builder.SetHideTableCellIfEmpty(!collapsed && style.EmptyCells() == EEmptyCells::kHide);
    builder.SetCacheSlot(cache);
}
