//! Source-sized pages with a host-supplied default sheet. Each page has one
//! border box and a block flow that resumes from the previous page.
//!
//! ```
//! use paged_layout::{PageAreaEngine, PagedLayoutEngine};
//! use layout_base::internal::layout_algorithm_set::IPagedLayoutEngine;
//!
//! let pages: Box<dyn IPagedLayoutEngine> =
//!     Box::new(PagedLayoutEngine::new(Box::new(PageAreaEngine)));
//! assert_eq!(pages.PerformanceOwner(), "paged_layout");
//! ```
#![allow(non_snake_case)]

mod algorithm;
mod counters;
mod geometry;
mod margin_sizes;
mod margins;

use layout_base::{
    internal::{
        layout_algorithm_set::{
            validate_performance_owner, BlockAlgorithm, BlockLayoutParams, BlockMeasureParams,
            EmptyPageParams, ILayoutAlgorithmEngine, IPagedLayoutEngine,
        },
        min_max_sizes::MinMaxSizesResult,
    },
    layout_result::LayoutResult,
    physical_box_fragment::PhysicalBoxFragment,
};
pub use page_area::PageAreaEngine;

pub struct PagedLayoutEngine {
    area: Box<BlockAlgorithm>,
}

impl PagedLayoutEngine {
    pub fn new(area: Box<BlockAlgorithm>) -> Self {
        validate_performance_owner("page_area", area.PerformanceOwner(), area.RootTraceName());
        Self { area }
    }
}

impl Default for PagedLayoutEngine {
    fn default() -> Self {
        Self::new(Box::new(PageAreaEngine))
    }
}

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
    for PagedLayoutEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    fn RootTraceName(&self) -> Option<&'static str> {
        Some("paged_layout.RootLayout")
    }

    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        let _trace = browser_tracing::span("layout", "paged_layout.Measure");
        self.area.Measure(input)
    }

    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        let _trace = browser_tracing::span("layout", "paged_layout.Layout");
        algorithm::Layout(params, self.area.as_ref())
    }
}

impl IPagedLayoutEngine for PagedLayoutEngine {
    fn EmptyPage(&self, params: EmptyPageParams<'_>) -> *const PhysicalBoxFragment {
        let _trace = browser_tracing::span("layout", "paged_layout.EmptyPage");
        // paginated_root_layout_algorithm.cc:165-190. Positioning has
        // no preceding counter context. The parent revisits added pages.
        let mut counters = counters::PageCounters::default();
        let (page, _) = algorithm::LayoutPage(
            params.container,
            params.index as usize,
            &params.previous.PropagatedPageName(),
            algorithm::PageContent::Flow(params.previous.GetBreakToken(), params.layout_area),
            &mut counters,
        );
        *params.needs_total = counters.NeedsTotalPageCount();
        page
    }
}
