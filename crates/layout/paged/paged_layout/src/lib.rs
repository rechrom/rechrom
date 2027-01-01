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

use layout_base::internal::layout_algorithm_set::{validate_performance_owner, BlockAlgorithm};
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
