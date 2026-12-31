#![allow(non_snake_case)]
use crate::columns::{ColumnVisitor, VisitLayoutTableColumn};
pub use crate::distribution::*;
use foundation::{HeapVector, Vector};
use crate::types::{Column, Columns};
use layout_base::internal::{
    block_node::BlockNode,
    layout_object::LayoutObject,
};

// cpp: layoutng_table/table_layout_utils.h:111-132
#[derive(Clone, Copy)]
pub struct ColspanCell {
    pub column_start: u32,
    pub span: u32,
    pub remaining_rows: u32,
}

#[derive(Default)]
pub struct ColspanCellTabulator {
    current_column: u32,
    colspanned_cells: Vector<ColspanCell>,
}
impl ColspanCellTabulator {
    pub fn CurrentColumn(&self) -> u32 {
        self.current_column
    }
    // cpp: layoutng_table/table_layout_utils.cc:1642-1644
    pub fn StartRow(&mut self) {
        self.current_column = 0;
    }
    // cpp: layoutng_table/table_layout_utils.cc:1647-1660
    pub fn EndRow(&mut self) {
        for cell in &mut self.colspanned_cells {
            cell.remaining_rows = cell.remaining_rows.wrapping_sub(1);
        }
        self.colspanned_cells
            .retain(|cell| cell.remaining_rows != 0);
        self.colspanned_cells
            .sort_unstable_by_key(|cell| cell.column_start);
    }
    // cpp: layoutng_table/table_layout_utils.cc:1663-1670
    pub fn FindNextFreeColumn(&mut self) {
        for cell in &self.colspanned_cells {
            let end = cell.column_start.wrapping_add(cell.span);
            if cell.column_start <= self.current_column && end > self.current_column {
                self.current_column = end;
            }
        }
    }
    // cpp: layoutng_table/table_layout_utils.cc:1672-1678
    pub fn ProcessCell(&mut self, cell: &BlockNode) {
        let colspan = crate::cell::LayoutInputNodeTableCellColspanFromTable(&cell);
        let rowspan = crate::cell::LayoutInputNodeTableCellRowspanFromTable(&cell);
        if rowspan > 1 {
            self.colspanned_cells.push(ColspanCell {
                column_start: self.current_column,
                span: colspan,
                remaining_rows: rowspan,
            });
        }
        self.current_column = self.current_column.wrapping_add(colspan);
    }
}

// cpp: layoutng_table/table_layout_utils.h:164-173
pub const fn ComputeMaxColumn(current_column: u32, colspan: u32, is_fixed_layout: bool) -> u32 {
    current_column.wrapping_add(if is_fixed_layout { colspan } else { 1 })
}

// cpp: layoutng_table/table_layout_utils.cc:336-383
pub struct ColumnConstraintsBuilder<'a> {
    columns: &'a mut Columns,
    is_fixed_layout: bool,
    colgroup_constraint: Option<Column>,
}
impl<'a> ColumnConstraintsBuilder<'a> {
    pub fn new(columns: &'a mut Columns, is_fixed_layout: bool) -> Self {
        Self {
            columns,
            is_fixed_layout,
            colgroup_constraint: None,
        }
    }
}
impl ColumnVisitor for ColumnConstraintsBuilder<'_> {
    fn VisitCol(&mut self, column: &BlockNode, _start: u32, span: u32) {
        let default = if !self.is_fixed_layout {
            self.colgroup_constraint.and_then(|v| v.max_inline_size)
        } else {
            None
        };
        let constraint = crate::types::TableTypesCreateColumnFromTable(column.Style(), default, self.is_fixed_layout);
        for _ in 0..span {
            self.columns.data.push(constraint);
        }
        unsafe { &mut *column.GetLayoutBox() }.ClearNeedsLayout();
    }
    fn EnterColgroup(&mut self, colgroup: &BlockNode, _start: u32) {
        self.colgroup_constraint = Some(crate::types::TableTypesCreateColumnFromTable(
            colgroup.Style(),
            None,
            self.is_fixed_layout,
        ));
    }
    fn LeaveColgroup(&mut self, colgroup: &BlockNode, _start: u32, span: u32, has_children: bool) {
        if !has_children {
            for _ in 0..span {
                self.columns.data.push(self.colgroup_constraint.unwrap());
            }
        }
        self.colgroup_constraint = None;
        unsafe { &mut *colgroup.GetLayoutBox() }.ClearNeedsLayout();
        ClearColumnChildrenNeedsLayout(colgroup);
    }
}

// cpp: layoutng_table/layout_table_column.cc:141-148
// The children are accessed through the source source virtual child list.
fn ClearColumnChildrenNeedsLayout(column: &BlockNode) {
    let object = unsafe { &*column.GetLayoutBox().cast::<LayoutObject>() };
    object.CheckIsNotDestroyed();
    debug_assert!(object.IsLayoutTableCol());
    let mut child = object.SlowFirstChild();
    while !child.is_null() {
        let object = unsafe { &mut *child };
        object.ClearNeedsLayout();
        child = object.NextSibling();
    }
}

// cpp: layoutng_table/table_layout_utils.cc:386-393
pub fn ComputeColumnElementConstraints(
    columns: &HeapVector<BlockNode>,
    is_fixed_layout: bool,
    constraints: &mut Columns,
) {
    VisitLayoutTableColumn(
        columns,
        u32::MAX,
        &mut ColumnConstraintsBuilder::new(constraints, is_fixed_layout),
    );
}
// cpp: layoutng_table/table_layout_utils.cc:1428-1447
pub fn ComputeMaximumNonMergeableColumnCount(
    columns: &HeapVector<BlockNode>,
    is_fixed_layout: bool,
) -> u32 {
    let mut constraints = Columns {
        data: Vector::new(),
    };
    ComputeColumnElementConstraints(columns, is_fixed_layout, &mut constraints);
    if constraints.data.is_empty() {
        return 0;
    }
    let mut index = constraints.data.len() - 1;
    while index > 0 && constraints.data[index].is_mergeable {
        index -= 1;
    }
    if index == 0 && constraints.data[0].is_mergeable {
        0
    } else {
        (index + 1) as u32
    }
}

// cpp: layoutng_table/table_layout_utils.cc:395-454
pub fn ComputeSectionInlineConstraints(
    section: &BlockNode,
    fixed: bool,
    first_section: bool,
    direction: foundation::WritingDirectionMode,
    borders: &layout_base::internal::table_borders::TableBorders,
    section_index: u32,
    row_index: &mut u32,
    cells: &mut crate::types::CellInlineConstraints,
    colspan: &mut crate::types::ColspanCells,
) {
    let mut tabulator = ColspanCellTabulator::default();
    let mut first_row = true;
    let mut row = BlockNode::from(section.FirstChild());
    while row.is_non_null() {
        tabulator.StartRow();
        let mut cell = BlockNode::from(row.FirstChild());
        while cell.is_non_null() {
            tabulator.FindNextFreeColumn();
            let span = crate::cell::LayoutInputNodeTableCellColspanFromTable(&cell);
            let ignore = fixed && (!first_section || !first_row);
            let max_column = ComputeMaxColumn(tabulator.CurrentColumn(), span, fixed) as usize;
            if max_column >= cells.len() {
                cells.resize(max_column, None);
            }
            if !ignore {
                let border = crate::borders::TableBordersCellBorderFromTable(
                    borders,
                    &cell,
                    *row_index,
                    tabulator.CurrentColumn(),
                    section_index,
                    direction,
                );
                let padding = crate::borders::TableBordersCellPaddingForMeasureFromTable(
                    borders,
                    cell.Style(),
                    direction,
                );
                let constraint = crate::types::TableTypesCreateCellInlineConstraintFromTable(
                    &cell, direction, fixed, &border, &padding,
                );
                if span == 1 {
                    let slot = &mut cells[tabulator.CurrentColumn() as usize];
                    if let Some(existing) = slot {
                        existing.Encompass(&constraint);
                    } else {
                        *slot = Some(constraint);
                    }
                } else {
                    colspan.push(
                        crate::types::ColspanCell::new(
                            &constraint,
                            tabulator.CurrentColumn(),
                            span,
                        ),
                    );
                }
            }
            tabulator.ProcessCell(&cell);
            cell = BlockNode::from(cell.NextSibling());
        }
        first_row = false;
        *row_index = row_index.wrapping_add(1);
        tabulator.EndRow();
        row = BlockNode::from(row.NextSibling());
    }
}
// cpp: layoutng_table/table_layout_utils.cc:1450-1485
pub fn ComputeColumnConstraints(
    table: &BlockNode,
    grouped: &crate::types::TableGroupedChildren,
    borders: &layout_base::internal::table_borders::TableBorders,
    _border_padding: &layout_geometry::geometry::box_strut::BoxStrut,
) -> std::sync::Arc<Columns> {
    let style = table.Style();
    let fixed = style.IsFixedTableLayout();
    let (mut cells, mut colspan) = (Vector::new(), Vector::new());
    let mut columns = Columns {
        data: Vector::new(),
    };
    ComputeColumnElementConstraints(&grouped.columns, fixed, &mut columns);
    let mut first = true;
    let (mut row_index, mut section_index) = (0, 0);
    let mut it = grouped.begin();
    let end = grouped.end();
    while !it.Equals(&end) {
        let section = it.Dereference();
        if !crate::section::LayoutInputNodeIsEmptyTableSectionFromTable(&section) {
            ComputeSectionInlineConstraints(
                &section,
                fixed,
                first,
                style.GetWritingDirection(),
                borders,
                section_index,
                &mut row_index,
                &mut cells,
                &mut colspan,
            );
            first = false;
        }
        section_index += 1;
        it.Increment();
    }
    ApplyCellConstraintsToColumnConstraints(
        &cells,
        style.TableBorderSpacing().inline_size,
        fixed,
        &mut colspan,
        &mut columns,
    );
    std::sync::Arc::new(columns)
}

pub use crate::measurement::ComputeSectionMinimumRowBlockSizes;
