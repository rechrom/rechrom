//! Measure anonymous column content and lay out one fragmentainer with
//! block formatting. The caller supplies the column size and break token.
//!
//! ```
//! use column_content::ColumnContentEngine;
//! use layout_base::internal::layout_algorithm_set::BlockAlgorithm;
//!
//! let content: Box<BlockAlgorithm> = Box::new(ColumnContentEngine);
//! assert_eq!(content.PerformanceOwner(), "column_content");
//! ```
#![allow(non_snake_case)]

use layout_algo_block::block_layout_algorithm::BlockLayoutAlgorithm;
use layout_base::{
    internal::{
        layout_algorithm_set::{BlockLayoutParams, BlockMeasureParams, ILayoutAlgorithmEngine},
        min_max_sizes::MinMaxSizesResult,
    },
    layout_result::LayoutResult,
    physical_fragment::BoxType,
};

#[derive(Default)]
pub struct ColumnContentEngine;

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
    for ColumnContentEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    // Blink core/layout/column_layout_algorithm.cc:432-448. Width queries
    // use the anonymous block's intrinsic sizes before column distribution.
    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        let _trace = browser_tracing::span("layout", "column_content.Measure");
        BlockLayoutAlgorithm::new(input.params).ComputeMinMaxSizes(input.float_input)
    }

    // Blink core/layout/column_layout_algorithm.cc:935-948,1628-1642.
    // Both the balancing pass and the final pass produce real column boxes.
    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        let _trace = browser_tracing::span("layout", "column_content.Layout");
        let mut column = BlockLayoutAlgorithm::new(params);
        column.SetBoxType(BoxType::kColumnBox);
        column.Layout()
    }
}
