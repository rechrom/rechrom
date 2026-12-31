#![allow(non_snake_case)]
use crate::algorithm::TableLayoutAlgorithm;
use crate::{
    caption::LayoutTableCaption, cell::LayoutTableCell, column::LayoutTableColumn,
    row::LayoutTableRow, section::LayoutTableSection, table::LayoutTable,
};
use foundation::LayoutUnit;
use foundation::MakeGarbageCollected;
use layout_base::internal::{
    algorithm_entry::{LayoutAlgorithmImplementation, MeasureAlgorithm, RunAlgorithm},
    layout_algorithm_set::{
        BlockAlgorithm, BlockLayoutParams, BlockMeasureParams, ILayoutAlgorithmEngine,
        ITableLayoutEngine,
    },
    min_max_sizes::MinMaxSizesResult,
};
use layout_base::internal::{
    layout_object::LayoutObject, layout_object_factory_set::LayoutObjectCreation,
};
use layout_base::layout_registry::LayoutRegistry;
use layout_base::layout_result::LayoutResult;
use layout_base::{
    box_fragment_builder::BoxFragmentBuilder,
    internal::{constraint_space::ConstraintSpace, table_node::TableNode},
};
use layout_geometry::geometry::box_strut::BoxStrut;
use layout_style::style::computed_style::ComputedStyle;
use std::sync::Arc;
use style_values::EDisplay;
// cpp: layoutng_table/assembly.cc:22-44
impl layout_base::internal::layout_object_factory_set::ILayoutObjectFactory for TableLayoutEngine {
    fn Create(
        &self,
        creation: &LayoutObjectCreation<'_>,
        style: &ComputedStyle,
    ) -> *mut LayoutObject {
        let element = creation.node;
        match style.Display() {
            EDisplay::kTable | EDisplay::kInlineTable => {
                MakeGarbageCollected(LayoutTable::new(element)).cast()
            }
            EDisplay::kTableRowGroup
            | EDisplay::kTableHeaderGroup
            | EDisplay::kTableFooterGroup => {
                MakeGarbageCollected(LayoutTableSection::new(element)).cast()
            }
            EDisplay::kTableRow => MakeGarbageCollected(LayoutTableRow::new(element)).cast(),
            EDisplay::kTableColumnGroup | EDisplay::kTableColumn => {
                MakeGarbageCollected(LayoutTableColumn::new(element)).cast()
            }
            EDisplay::kTableCell => MakeGarbageCollected(LayoutTableCell::new(element)).cast(),
            EDisplay::kTableCaption => {
                MakeGarbageCollected(LayoutTableCaption::new(element)).cast()
            }
            other => panic!("CreateTableObject is unreachable for {other:?}"),
        }
    }
}

// cpp: layoutng_table/assembly.h:3-3
// cpp: layoutng_table/assembly.cc:61-72
pub fn Register(registry: &mut LayoutRegistry, table: Arc<dyn ITableLayoutEngine>) {
    registry.objects.table = Some(table.clone());
    registry.algorithms.table = Some(table);
}

pub struct TableLayoutEngine {
    row: Box<BlockAlgorithm>,
    section: Box<BlockAlgorithm>,
}

impl TableLayoutEngine {
    pub fn new(row: Box<BlockAlgorithm>, section: Box<BlockAlgorithm>) -> Self {
        Self { row, section }
    }
}

impl Default for TableLayoutEngine {
    fn default() -> Self {
        Self::new(
            Box::new(crate::TableRowEngine),
            Box::new(crate::TableSectionEngine),
        )
    }
}

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
    for TableLayoutEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }
    fn RootTraceName(&self) -> Option<&'static str> {
        TableLayoutAlgorithm::ROOT_TRACE_NAME
    }
    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        RunAlgorithm::<TableLayoutAlgorithm>(params)
    }
    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        MeasureAlgorithm::<TableLayoutAlgorithm>(input.params, input.float_input)
    }
}

impl ITableLayoutEngine for TableLayoutEngine {
    fn Row(&self) -> &BlockAlgorithm {
        self.row.as_ref()
    }
    fn Section(&self) -> &BlockAlgorithm {
        self.section.as_ref()
    }

    fn InlineSize(
        &self,
        node: &TableNode,
        space: &ConstraintSpace,
        padding: &BoxStrut,
    ) -> LayoutUnit {
        crate::node::TableNodeComputeTableInlineSizeFromTable(node, space, padding)
    }
    fn CaptionBlockSize(&self, node: &TableNode, space: &ConstraintSpace) -> LayoutUnit {
        crate::node::TableNodeComputeCaptionBlockSizeFromTable(node, space)
    }
    fn Borders<'a>(&self, node: &'a TableNode) -> &'a BoxStrut {
        unsafe { &*crate::node::TableNodeGetTableBordersStrutFromTable(node) }
    }
    fn FinalizeCell(&self, size: LayoutUnit, builder: &mut BoxFragmentBuilder) {
        crate::measurement::FinalizeTableCellLayout(size, builder);
    }
}
