#![allow(non_snake_case)]
use layout_base::internal::{
    algorithm_entry::{LayoutAlgorithmImplementation, MeasureAlgorithm, RunAlgorithm},
    layout_algorithm_set::{
        BlockLayoutParams, BlockMeasureParams, IBlockLayoutEngine, ILayoutAlgorithmEngine,
    },
    min_max_sizes::MinMaxSizesResult,
};
use layout_base::layout_result::LayoutResult;

use layout_base::layout_registry::LayoutRegistry;

use crate::block_layout_algorithm::BlockLayoutAlgorithm;
use crate::simplified_layout_algorithm::RunSimplifiedLayout;

// cpp: layoutng_block/assembly.h:3-3
// cpp: layoutng_block/assembly.cc:6-9
pub fn Register(registry: &mut LayoutRegistry) {
    registry.algorithms.block = Some(std::sync::Arc::new(BlockLayoutEngine));
}

pub struct BlockLayoutEngine;

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
    for BlockLayoutEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        "layout_algo_block"
    }
    fn RootTraceName(&self) -> Option<&'static str> {
        BlockLayoutAlgorithm::ROOT_TRACE_NAME
    }
    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        RunAlgorithm::<BlockLayoutAlgorithm>(params)
    }
    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        MeasureAlgorithm::<BlockLayoutAlgorithm>(input.params, input.float_input)
    }
}

impl IBlockLayoutEngine for BlockLayoutEngine {
    fn LayoutSimplified(
        &self,
        params: BlockLayoutParams<'_>,
        previous: &LayoutResult,
    ) -> *const LayoutResult {
        RunSimplifiedLayout(params, previous)
    }
}
