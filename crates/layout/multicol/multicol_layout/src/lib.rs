//! Size and balance a multicol container using one supplied column algorithm.
//! The same engine rechecks spanner eligibility after style changes.
//!
//! ```
//! use layout_base::layout_registry::LayoutRegistry;
//! use multicol_layout::{ColumnContentEngine, MulticolLayoutEngine, Register};
//! use std::sync::Arc;
//!
//! let mut registry = LayoutRegistry::default();
//! let engine = MulticolLayoutEngine::new(Box::new(ColumnContentEngine));
//! Register(&mut registry, Arc::new(engine));
//! assert!(Arc::ptr_eq(registry.algorithms.multicol.as_ref().unwrap(),
//!                     registry.objects.multicol.as_ref().unwrap()));
//! ```
#![allow(non_snake_case)]

mod algorithm;
mod gaps;
mod geometry;
mod parts;
mod spanners;
mod token;

use algorithm::ColumnLayoutAlgorithm;
pub use column_content::ColumnContentEngine;
pub use layout_base::internal::layout_algorithm_set::IMulticolLayoutEngine;
use layout_base::{
    box_fragment_builder::BoxFragmentBuilder,
    internal::{
        layout_algorithm_set::{
            validate_performance_owner, BlockAlgorithm, BlockLayoutParams, BlockMeasureParams,
            ILayoutAlgorithmEngine,
        },
        layout_box::LayoutBox,
        min_max_sizes::MinMaxSizesResult,
    },
    layout_registry::LayoutRegistry,
    layout_result::LayoutResult,
    physical_box_fragment::PhysicalBoxFragment,
};
use std::sync::Arc;

pub struct MulticolLayoutEngine {
    content: Box<BlockAlgorithm>,
}

impl MulticolLayoutEngine {
    pub fn new(content: Box<BlockAlgorithm>) -> Self {
        validate_performance_owner(
            "column_content",
            content.PerformanceOwner(),
            content.RootTraceName(),
        );
        Self { content }
    }
}

impl Default for MulticolLayoutEngine {
    fn default() -> Self {
        Self::new(Box::new(ColumnContentEngine))
    }
}

pub fn Register(registry: &mut LayoutRegistry, engine: Arc<dyn IMulticolLayoutEngine>) {
    registry.algorithms.multicol = Some(engine.clone());
    registry.objects.multicol = Some(engine);
}

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
    for MulticolLayoutEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        let _trace = browser_tracing::span("layout", "multicol_layout.Measure");
        ColumnLayoutAlgorithm::new(input.params, self.content.as_ref()).Measure()
    }

    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        let _trace = browser_tracing::span("layout", "multicol_layout.Layout");
        ColumnLayoutAlgorithm::new(params, self.content.as_ref()).Layout()
    }
}

impl IMulticolLayoutEngine for MulticolLayoutEngine {
    fn CreateEmptyColumn(
        &self,
        container: &BoxFragmentBuilder,
        previous: &PhysicalBoxFragment,
        layout: &mut dyn FnMut(BlockLayoutParams<'_>) -> *const PhysicalBoxFragment,
    ) -> *const PhysicalBoxFragment {
        let _trace = browser_tracing::span("layout", "multicol_layout.CreateEmptyColumn");
        algorithm::CreateEmptyColumn(container, previous, layout)
    }

    fn InvalidateColumnSpanners(&self, container: &mut LayoutBox) {
        let _trace = browser_tracing::span("layout", "multicol_layout.InvalidateColumnSpanners");
        spanners::MarkColumnSpannerCandidatesForLayoutIfNeeded(container);
    }
}
