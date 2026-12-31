//! Lay out the cells of one row, preserving alignment and break tokens.
//! Pass `Box::new(TableRowEngine)` to `TableLayoutEngine::new`.
//! Table measures cells directly. Blink never requests intrinsic row sizes.
//!
//! ```
//! use layout_base::internal::layout_algorithm_set::BlockAlgorithm;
//! let row: Box<BlockAlgorithm> = Box::new(table_row::TableRowEngine);
//! assert_eq!(row.PerformanceOwner(), "table_row");
//! ```
mod algorithm;
mod token;

use algorithm::TableRowLayoutAlgorithm;
use layout_base::{
    internal::{
        algorithm_entry::{MeasureAlgorithm, RunAlgorithm},
        layout_algorithm_set::{BlockLayoutParams, BlockMeasureParams, ILayoutAlgorithmEngine},
        min_max_sizes::MinMaxSizesResult,
    },
    layout_result::LayoutResult,
};

#[derive(Default)]
pub struct TableRowEngine;

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>> for TableRowEngine {
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        RunAlgorithm::<TableRowLayoutAlgorithm>(params)
    }

    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        MeasureAlgorithm::<TableRowLayoutAlgorithm>(input.params, input.float_input)
    }
}
