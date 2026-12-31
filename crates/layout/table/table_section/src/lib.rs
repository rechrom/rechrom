//! Lay out a table section by dispatching its rows through BlockNode.
//! Pass `Box::new(TableSectionEngine)` to `TableLayoutEngine::new`.
//! Table measures cells directly. Blink never requests intrinsic section sizes.
//!
//! ```
//! use layout_base::internal::layout_algorithm_set::BlockAlgorithm;
//! let section: Box<BlockAlgorithm> = Box::new(table_section::TableSectionEngine);
//! assert_eq!(section.PerformanceOwner(), "table_section");
//! ```
mod algorithm;

use algorithm::TableSectionLayoutAlgorithm;
use layout_base::{
    internal::{
        algorithm_entry::{MeasureAlgorithm, RunAlgorithm},
        layout_algorithm_set::{BlockLayoutParams, BlockMeasureParams, ILayoutAlgorithmEngine},
        min_max_sizes::MinMaxSizesResult,
    },
    layout_result::LayoutResult,
};

#[derive(Default)]
pub struct TableSectionEngine;

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
    for TableSectionEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        RunAlgorithm::<TableSectionLayoutAlgorithm>(params)
    }

    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        MeasureAlgorithm::<TableSectionLayoutAlgorithm>(input.params, input.float_input)
    }
}
