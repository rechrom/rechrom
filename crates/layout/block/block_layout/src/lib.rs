//! Block sizing, layout and reuse. Supply one ordinary flow algorithm for
//! all nodes and passes. BlockNode selects a full pass if reuse declines.
//!
//! ```
//! use block_layout::{BlockFlowEngine, BlockLayoutEngine, IBlockLayoutEngine, Register};
//! use layout_base::layout_registry::LayoutRegistry;
//! use std::sync::Arc;
//!
//! let mut registry = LayoutRegistry::default();
//! let block: Arc<dyn IBlockLayoutEngine> =
//!     Arc::new(BlockLayoutEngine::new(Box::new(BlockFlowEngine)));
//! Register(&mut registry, block.clone());
//! assert!(Arc::ptr_eq(&block, registry.algorithms.block.as_ref().unwrap()));
//! ```
#![allow(non_snake_case)]

mod simplified;

pub use block_flow::BlockFlowEngine;
pub use layout_base::internal::layout_algorithm_set::IBlockLayoutEngine;
use layout_base::{
    internal::{
        layout_algorithm_set::{
            validate_performance_owner, BlockAlgorithm, BlockLayoutParams, BlockMeasureParams,
            ILayoutAlgorithmEngine,
        },
        min_max_sizes::MinMaxSizesResult,
    },
    layout_registry::LayoutRegistry,
    layout_result::LayoutResult,
};
use std::sync::Arc;

pub struct BlockLayoutEngine {
    flow: Box<BlockAlgorithm>,
}

impl BlockLayoutEngine {
    pub fn new(flow: Box<BlockAlgorithm>) -> Self {
        validate_performance_owner("block_flow", flow.PerformanceOwner(), flow.RootTraceName());
        Self { flow }
    }
}

impl Default for BlockLayoutEngine {
    fn default() -> Self {
        Self::new(Box::new(BlockFlowEngine))
    }
}

pub fn Register(registry: &mut LayoutRegistry, engine: Arc<dyn IBlockLayoutEngine>) {
    registry.algorithms.block = Some(engine);
}

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
    for BlockLayoutEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    fn RootTraceName(&self) -> Option<&'static str> {
        Some("block_layout.RootLayout")
    }

    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        let _trace = browser_tracing::span("layout", "block_layout.Measure");
        self.flow.Measure(input)
    }

    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        let _trace = browser_tracing::span("layout", "block_layout.Layout");
        self.flow.Layout(params)
    }
}

impl IBlockLayoutEngine for BlockLayoutEngine {
    // Blink core/layout/block_node.cc:538-560,1491-1500. Reuse borrows
    // the previous result. A null result tells BlockNode to redispatch
    // by node kind, which can select a different engine (e.g. Flex).
    fn LayoutSimplified(
        &self,
        params: BlockLayoutParams<'_>,
        previous: &LayoutResult,
    ) -> *const LayoutResult {
        let _trace = browser_tracing::span("layout", "block_layout.LayoutSimplified");
        simplified::RunSimplifiedLayout(params, previous)
    }
}
