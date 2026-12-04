#![allow(non_snake_case)]
#![allow(non_upper_case_globals)]

use foundation::{HeapVector, LayoutUnit, Vector, Visitor};
use style_values::{EDisplay};
use layout_geometry::geometry::box_strut::BoxStrut;

use super::super::block_node::BlockNode;
use super::super::layout_input_node::LayoutInputNode;
use super::super::min_max_sizes::MinMaxSizes;

// The value members below (CellInlineConstraint and Column ::Encompass,
// TableGroupedChildren construction and iteration) read only these records and
// the BlockNode, so their table_layout_algorithm_types.cc bodies live with the
// declarations. TableTypes::Create* need the table algorithm and stay in
// `layout_algo_table::table_layout_algorithm_types`.

// cpp: layoutng/internal/table_layout_algorithm_types.h:24-28
pub struct TableTypes;

impl TableTypes {
    // The source constexpr is a LayoutUnit; its external Rust owner does not
    // yet expose a const constructor. Preserve its value and type as a method.
    pub fn kTableMaxInlineSize() -> LayoutUnit {
        LayoutUnit::from_signed(1_000_000)
    }
}

// cpp: layoutng/internal/table_layout_algorithm_types.h:30-42
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CellInlineConstraint {
    pub min_inline_size: LayoutUnit,
    pub max_inline_size: LayoutUnit,
    pub percent: Option<f32>,
    pub percent_border_padding: LayoutUnit,
    pub is_constrained: bool,
}

impl CellInlineConstraint {
    // cpp: layoutng/internal/table_layout_algorithm_types.h:39
    // cpp: layoutng_table/table_layout_algorithm_types.cc:238-262
    pub fn Encompass(&mut self, other: &CellInlineConstraint) {
        self.min_inline_size = self.min_inline_size.max(other.min_inline_size);
        self.max_inline_size = if self.is_constrained == other.is_constrained {
            self.max_inline_size.max(other.max_inline_size)
        } else if self.is_constrained {
            self.max_inline_size.max(other.min_inline_size)
        } else {
            debug_assert!(other.is_constrained);
            self.min_inline_size.max(other.max_inline_size)
        };
        self.is_constrained |= other.is_constrained;
        if other.percent > self.percent {
            self.percent = other.percent;
            self.percent_border_padding = other.percent_border_padding;
        }
    }
}

// cpp: layoutng/internal/table_layout_algorithm_types.h:44-56
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ColspanCell {
    pub cell_inline_constraint: CellInlineConstraint,
    pub start_column: u32,
    pub span: u32,
}

impl ColspanCell {
    pub fn new(
        cell_inline_constraint: &CellInlineConstraint,
        start_column: u32,
        span: u32,
    ) -> Self {
        Self {
            cell_inline_constraint: *cell_inline_constraint,
            start_column,
            span,
        }
    }
}

// cpp: layoutng/internal/table_layout_algorithm_types.h:58-101
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Column {
    pub min_inline_size: Option<LayoutUnit>,
    pub max_inline_size: Option<LayoutUnit>,
    pub percent: Option<f32>,
    pub percent_border_padding: LayoutUnit,
    pub is_constrained: bool,
    pub is_collapsed: bool,
    pub is_table_fixed: bool,
    pub is_mergeable: bool,
}

impl Column {
    pub fn new(
        min_inline_size: Option<LayoutUnit>,
        max_inline_size: Option<LayoutUnit>,
        percent: Option<f32>,
        percent_border_padding: LayoutUnit,
        is_constrained: bool,
        is_collapsed: bool,
        is_table_fixed: bool,
        is_mergeable: bool,
    ) -> Self {
        Self {
            min_inline_size,
            max_inline_size,
            percent,
            percent_border_padding,
            is_constrained,
            is_collapsed,
            is_table_fixed,
            is_mergeable,
        }
    }

    // cpp: layoutng/internal/table_layout_algorithm_types.h:104-110
    pub fn ResolvePercentInlineSize(
        &self,
        percentage_resolution_inline_size: LayoutUnit,
    ) -> LayoutUnit {
        let percent = self.percent.expect("percentage column size is required");
        std::cmp::max(
            self.min_inline_size.unwrap_or_default(),
            LayoutUnit::from_f32(percent * percentage_resolution_inline_size.ToFloat() / 100.0)
                + self.percent_border_padding,
        )
    }

    // cpp: layoutng/internal/table_layout_algorithm_types.h:111-113
    pub fn IsFixed(&self) -> bool {
        self.is_constrained && self.percent.is_none() && self.max_inline_size.is_some()
    }

    // cpp: layoutng/internal/table_layout_algorithm_types.h:103
    // cpp: layoutng_table/table_layout_algorithm_types.cc:264-306
    pub fn Encompass(&mut self, cell: &Option<CellInlineConstraint>) {
        let Some(cell) = cell else {
            return;
        };
        if self.is_constrained && self.is_table_fixed {
            return;
        }
        if !self.is_table_fixed {
            self.is_mergeable = false;
        }
        if let Some(min) = self.min_inline_size {
            if min < cell.min_inline_size {
                self.min_inline_size = Some(cell.min_inline_size);
            }
            self.max_inline_size = Some(if self.is_constrained {
                self.max_inline_size
                    .expect("constrained column maximum")
                    .max(if cell.is_constrained {
                        cell.max_inline_size
                    } else {
                        cell.min_inline_size
                    })
            } else {
                self.max_inline_size
                    .unwrap_or_default()
                    .max(cell.max_inline_size)
            });
        } else {
            self.min_inline_size = Some(cell.min_inline_size);
            self.max_inline_size = Some(cell.max_inline_size);
        }
        if let (Some(min), Some(max)) = (self.min_inline_size, self.max_inline_size) {
            self.max_inline_size = Some(min.max(max));
        }
        if cell.percent > self.percent {
            self.percent = cell.percent;
            self.percent_border_padding = cell.percent_border_padding;
        }
        self.is_constrained |= cell.is_constrained;
    }
}

// cpp: layoutng/internal/table_layout_algorithm_types.h:116-139
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CellBlockConstraint {
    pub min_block_size: LayoutUnit,
    pub borders: BoxStrut,
    pub column_index: u32,
    pub effective_rowspan: u32,
    pub is_constrained: bool,
    pub has_descendant_that_depends_on_percentage_block_size: bool,
}

impl CellBlockConstraint {
    pub fn new(
        min_block_size: LayoutUnit,
        borders: BoxStrut,
        column_index: u32,
        effective_rowspan: u32,
        is_constrained: bool,
        has_descendant_that_depends_on_percentage_block_size: bool,
    ) -> Self {
        Self {
            min_block_size,
            borders,
            column_index,
            effective_rowspan,
            is_constrained,
            has_descendant_that_depends_on_percentage_block_size,
        }
    }
}

// cpp: layoutng/internal/table_layout_algorithm_types.h:141-180
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RowspanCell {
    pub start_row: u32,
    pub effective_rowspan: u32,
    pub min_block_size: LayoutUnit,
}

impl RowspanCell {
    pub fn new(start_row: u32, effective_rowspan: u32, min_block_size: LayoutUnit) -> Self {
        Self {
            start_row,
            effective_rowspan,
            min_block_size,
        }
    }

    pub fn LessThan(&self, rhs: &Self) -> bool {
        let is_enclosed = |inner: &Self, outer: &Self| {
            inner.start_row >= outer.start_row
                && inner.start_row.wrapping_add(inner.effective_rowspan)
                    <= outer.start_row.wrapping_add(outer.effective_rowspan)
        };
        if self.start_row == rhs.start_row && self.effective_rowspan == rhs.effective_rowspan {
            return self.min_block_size > rhs.min_block_size;
        }
        if is_enclosed(self, rhs) {
            return true;
        }
        if is_enclosed(rhs, self) {
            return false;
        }
        self.start_row < rhs.start_row
    }
}

// cpp: layoutng/internal/table_layout_algorithm_types.h:182-194
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Row {
    pub block_size: LayoutUnit,
    pub start_cell_index: u32,
    pub cell_count: u32,
    pub baseline: Option<LayoutUnit>,
    pub percent: Option<f32>,
    pub is_constrained: bool,
    pub has_rowspan_start: bool,
    pub is_collapsed: bool,
}

// cpp: layoutng/internal/table_layout_algorithm_types.h:196-204
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Section {
    pub start_row: u32,
    pub row_count: u32,
    pub block_size: LayoutUnit,
    pub percent: Option<f32>,
    pub is_constrained: bool,
    pub is_tbody: bool,
    pub needs_redistribution: bool,
}

// cpp: layoutng/internal/table_layout_algorithm_types.h:223-233
// The scoped_refptr ownership of RefCountedData<Vector<Column>> is mapped at
// call sites to Arc<Columns>; this record keeps the source's data member.
pub struct Columns {
    pub data: Vector<Column>,
}

pub type CellInlineConstraints = Vector<Option<CellInlineConstraint>>;
pub type ColspanCells = Vector<ColspanCell>;
pub type Caption = MinMaxSizes;
pub type CellBlockConstraints = Vector<CellBlockConstraint>;
pub type RowspanCells = Vector<RowspanCell>;
pub type Rows = Vector<Row>;
pub type Sections = Vector<Section>;

// cpp: layoutng/internal/table_layout_algorithm_types.h:240-267
#[repr(C)]
pub struct TableGroupedChildren {
    pub captions: HeapVector<BlockNode>,
    pub columns: HeapVector<BlockNode>,
    pub header: BlockNode,
    pub bodies: HeapVector<BlockNode>,
    pub footer: BlockNode,
}

impl TableGroupedChildren {
    // cpp: layoutng/internal/table_layout_algorithm_types.h:241
    // cpp: layoutng_table/table_layout_algorithm_types.cc:308-343
    pub fn new(table: &BlockNode) -> Self {
        let mut grouped = TableGroupedChildren {
            captions: HeapVector::new(),
            columns: HeapVector::new(),
            header: BlockNode::null(),
            bodies: HeapVector::new(),
            footer: BlockNode::null(),
        };
        let mut child = table.FirstChild();
        while child.is_non_null() {
            let block_child = BlockNode::from(child.clone());
            if block_child.IsTableCaption() {
                grouped.captions.push(block_child);
            } else {
                match child.Style().Display() {
                    EDisplay::kTableColumn | EDisplay::kTableColumnGroup => {
                        grouped.columns.push(block_child)
                    }
                    EDisplay::kTableHeaderGroup => {
                        if !grouped.header.is_non_null() {
                            grouped.header = block_child;
                        } else {
                            grouped.bodies.push(block_child);
                        }
                    }
                    EDisplay::kTableRowGroup => grouped.bodies.push(block_child),
                    EDisplay::kTableFooterGroup => {
                        if !grouped.footer.is_non_null() {
                            grouped.footer = block_child;
                        } else {
                            grouped.bodies.push(block_child);
                        }
                    }
                    _ => panic!("unexpected table child"),
                }
            }
            child = Self::BlockChildNext(&child);
        }
        grouped
    }

    fn BlockChildNext(child: &LayoutInputNode) -> LayoutInputNode {
        BlockNode::from(child.clone()).NextSibling()
    }

    // cpp: layoutng/internal/table_layout_algorithm_types.h:264-265
    pub fn begin(&self) -> TableGroupedChildrenIterator {
        TableGroupedChildrenIterator::new(self, false)
    }
    pub fn end(&self) -> TableGroupedChildrenIterator {
        TableGroupedChildrenIterator::new(self, true)
    }

    // cpp: layoutng_table/table_layout_algorithm_types.cc:345-351
    pub fn Trace(&self, visitor: &mut Visitor) {
        for node in &self.captions {
            node.Trace(visitor);
        }
        for node in &self.columns {
            node.Trace(visitor);
        }
        self.header.Trace(visitor);
        for node in &self.bodies {
            node.Trace(visitor);
        }
        self.footer.Trace(visitor);
    }
}

impl Drop for TableGroupedChildren {
    // cpp: layoutng/internal/table_layout_algorithm_types.h:245-249
    fn drop(&mut self) {
        self.captions.clear();
        self.columns.clear();
        self.bodies.clear();
    }
}

// cpp: layoutng/internal/table_layout_algorithm_types.h:274-274
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurrentSection {
    kNone,
    kHead,
    kBody,
    kFoot,
    kEnd,
}

// cpp: layoutng/internal/table_layout_algorithm_types.h:271-298
#[repr(C)]
pub struct TableGroupedChildrenIterator {
    pub grouped_children_: *const TableGroupedChildren,
    pub current_section_: CurrentSection,
    pub body_vector_: *const HeapVector<BlockNode>,
    pub position_: u32,
}

impl TableGroupedChildrenIterator {
    // cpp: layoutng/internal/table_layout_algorithm_types.h:276-277
    // cpp: layoutng_table/table_layout_algorithm_types.cc:361-371
    pub fn new(grouped_children: &TableGroupedChildren, is_end: bool) -> Self {
        let mut result = TableGroupedChildrenIterator {
            grouped_children_: grouped_children,
            current_section_: if is_end {
                CurrentSection::kEnd
            } else {
                CurrentSection::kNone
            },
            body_vector_: std::ptr::null(),
            position_: 0,
        };
        if !is_end {
            result.AdvanceForwardToNonEmptySection();
        }
        result
    }

    // cpp: layoutng/internal/table_layout_algorithm_types.h:279 (operator++)
    // cpp: layoutng_table/table_layout_algorithm_types.cc:373-393
    pub fn Increment(&mut self) -> &mut Self {
        match self.current_section_ {
            CurrentSection::kHead | CurrentSection::kFoot => {
                self.AdvanceForwardToNonEmptySection()
            }
            CurrentSection::kBody => {
                self.position_ += 1;
                if self.position_ == unsafe { &*self.grouped_children_ }.bodies.size() {
                    self.AdvanceForwardToNonEmptySection();
                }
            }
            CurrentSection::kEnd => {}
            CurrentSection::kNone => panic!("invalid table iterator increment"),
        }
        self
    }

    // cpp: layoutng/internal/table_layout_algorithm_types.h:280 (operator--)
    // cpp: layoutng_table/table_layout_algorithm_types.cc:395-414
    pub fn Decrement(&mut self) -> &mut Self {
        match self.current_section_ {
            CurrentSection::kHead | CurrentSection::kFoot | CurrentSection::kEnd => {
                self.AdvanceBackwardToNonEmptySection()
            }
            CurrentSection::kBody => {
                if self.position_ == 0 {
                    self.AdvanceBackwardToNonEmptySection();
                } else {
                    self.position_ -= 1;
                }
            }
            CurrentSection::kNone => panic!("invalid table iterator decrement"),
        }
        self
    }

    // cpp: layoutng/internal/table_layout_algorithm_types.h:281 (operator*)
    // cpp: layoutng_table/table_layout_algorithm_types.cc:416-428
    pub fn Dereference(&self) -> BlockNode {
        let grouped = unsafe { &*self.grouped_children_ };
        match self.current_section_ {
            CurrentSection::kHead => grouped.header.clone(),
            CurrentSection::kFoot => grouped.footer.clone(),
            CurrentSection::kBody => unsafe { &*self.body_vector_ }
                .at(self.position_)
                .clone(),
            _ => panic!("invalid table iterator dereference"),
        }
    }

    // cpp: layoutng/internal/table_layout_algorithm_types.h:282 (operator==)
    // cpp: layoutng_table/table_layout_algorithm_types.cc:430-437
    pub fn Equals(&self, rhs: &Self) -> bool {
        self.current_section_ == rhs.current_section_
            && (self.current_section_ != CurrentSection::kBody
                || (self.body_vector_ == rhs.body_vector_ && self.position_ == rhs.position_))
    }

    // cpp: layoutng/internal/table_layout_algorithm_types.h:286-286
    pub fn TreatAsTBody(&self) -> bool {
        self.current_section_ == CurrentSection::kBody
    }

    // cpp: layoutng_table/table_layout_algorithm_types.cc:439-460
    fn AdvanceForwardToNonEmptySection(&mut self) {
        let grouped = unsafe { &*self.grouped_children_ };
        match self.current_section_ {
            CurrentSection::kNone => {
                self.current_section_ = CurrentSection::kHead;
                if !grouped.header.is_non_null() {
                    self.AdvanceForwardToNonEmptySection();
                }
            }
            CurrentSection::kHead => {
                self.current_section_ = CurrentSection::kBody;
                self.body_vector_ = &grouped.bodies;
                self.position_ = 0;
                if grouped.bodies.is_empty() {
                    self.AdvanceForwardToNonEmptySection();
                }
            }
            CurrentSection::kBody => {
                self.current_section_ = CurrentSection::kFoot;
                if !grouped.footer.is_non_null() {
                    self.AdvanceForwardToNonEmptySection();
                }
            }
            CurrentSection::kFoot => self.current_section_ = CurrentSection::kEnd,
            CurrentSection::kEnd => panic!("invalid table iterator forward advance"),
        }
    }

    // cpp: layoutng_table/table_layout_algorithm_types.cc:462-478
    fn AdvanceBackwardToNonEmptySection(&mut self) {
        let grouped = unsafe { &*self.grouped_children_ };
        match self.current_section_ {
            CurrentSection::kNone => panic!("invalid table iterator backward advance"),
            CurrentSection::kHead => self.current_section_ = CurrentSection::kNone,
            CurrentSection::kBody => {
                self.current_section_ = CurrentSection::kHead;
                if !grouped.header.is_non_null() {
                    self.AdvanceBackwardToNonEmptySection();
                }
            }
            CurrentSection::kFoot => {
                self.current_section_ = CurrentSection::kBody;
                self.body_vector_ = &grouped.bodies;
                if grouped.bodies.is_empty() {
                    self.AdvanceBackwardToNonEmptySection();
                } else {
                    self.position_ = grouped.bodies.size() - 1;
                }
            }
            CurrentSection::kEnd => {
                self.current_section_ = CurrentSection::kFoot;
                if !grouped.footer.is_non_null() {
                    self.AdvanceBackwardToNonEmptySection();
                }
            }
        }
    }
}
