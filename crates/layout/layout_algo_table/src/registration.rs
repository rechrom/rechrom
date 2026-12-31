#![allow(non_snake_case)]
use crate::table_layout_algorithm::TableLayoutAlgorithm;
use crate::{
    layout_table::LayoutTable, layout_table_caption::LayoutTableCaption,
    layout_table_cell::LayoutTableCell, layout_table_column::LayoutTableColumn,
    layout_table_row::LayoutTableRow, layout_table_section::LayoutTableSection,
};
use foundation::LayoutUnit;
use foundation::MakeGarbageCollected;
#[cfg(test)]
use layout_base::internal::layout_object_factory_set::LayoutObjectFactorySet;
use layout_base::internal::{
    algorithm_entry::{LayoutAlgorithmImplementation, MeasureAlgorithm, RunAlgorithm},
    layout_algorithm_set::{
        BlockLayoutParams, BlockMeasureParams, ILayoutAlgorithmEngine, ITableLayoutEngine,
    },
    min_max_sizes::MinMaxSizesResult,
};
use layout_base::internal::{
    layout_object::LayoutObject, layout_object_factory_set::LayoutObjectCreation,
};
use layout_base::layout_result::LayoutResult;
use layout_base::{
    box_fragment_builder::BoxFragmentBuilder,
    internal::{constraint_space::ConstraintSpace, table_node::TableNode},
};
use layout_base::{
    internal::algorithm_entry::LayoutAlgorithmEntryFor, layout_registry::LayoutRegistry,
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
// Object-only registration is restricted to the object-construction oracle.
// Production registers the source algorithms and objects together.
// cpp: layoutng_table/assembly.cc:62-63
#[cfg(test)]
pub(crate) fn RegisterTableObjects(objects: &mut LayoutObjectFactorySet) {
    objects.table = Some(Arc::new(TableLayoutEngine));
}

// cpp: layoutng_table/assembly.h:3-3
// cpp: layoutng_table/assembly.cc:61-72
pub fn Register(registry: &mut LayoutRegistry) {
    let table = Arc::new(TableLayoutEngine);
    registry.objects.table = Some(table.clone());
    registry.algorithms.table = Some(table);
    registry.algorithms.table_row = Some(LayoutAlgorithmEntryFor::<
        crate::table_row_layout_algorithm::TableRowLayoutAlgorithm,
    >("layout_algo_table"));
    registry.algorithms.table_section = Some(LayoutAlgorithmEntryFor::<
        crate::table_section_layout_algorithm::TableSectionLayoutAlgorithm,
    >("layout_algo_table"));
}

pub struct TableLayoutEngine;

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
    for TableLayoutEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        "layout_algo_table"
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
    fn InlineSize(
        &self,
        node: &TableNode,
        space: &ConstraintSpace,
        padding: &BoxStrut,
    ) -> LayoutUnit {
        crate::table_node::TableNodeComputeTableInlineSizeFromTable(node, space, padding)
    }
    fn CaptionBlockSize(&self, node: &TableNode, space: &ConstraintSpace) -> LayoutUnit {
        crate::table_node::TableNodeComputeCaptionBlockSizeFromTable(node, space)
    }
    fn Borders<'a>(&self, node: &'a TableNode) -> &'a BoxStrut {
        unsafe { &*crate::table_node::TableNodeGetTableBordersStrutFromTable(node) }
    }
    fn FinalizeCell(&self, size: LayoutUnit, builder: &mut BoxFragmentBuilder) {
        crate::table_row_measurement::FinalizeTableCellLayout(size, builder);
    }
}
