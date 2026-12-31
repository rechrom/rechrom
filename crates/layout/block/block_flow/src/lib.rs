//! Ordinary block flow. Each call creates a fresh algorithm for its node.
//! Anonymous columns also use the concrete algorithm with a column box type.
#![allow(non_snake_case)]

mod algorithm;
mod inline;
mod marker;
mod positioning;

#[cfg(feature = "block_only_host")]
mod excluded;

pub use algorithm::BlockLayoutAlgorithm;
use layout_base::{
    internal::{
        algorithm_entry::{MeasureAlgorithm, RunAlgorithm},
        layout_algorithm_set::{BlockLayoutParams, BlockMeasureParams, ILayoutAlgorithmEngine},
        min_max_sizes::MinMaxSizesResult,
    },
    layout_result::LayoutResult,
};

#[derive(Default)]
pub struct BlockFlowEngine;

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>> for BlockFlowEngine {
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    // Blink core/layout/block_node.cc:186-210. Both entry points use the
    // same algorithm type, including a retry after scrollbars change.
    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        MeasureAlgorithm::<BlockLayoutAlgorithm>(input.params, input.float_input)
    }

    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        RunAlgorithm::<BlockLayoutAlgorithm>(params)
    }
}
