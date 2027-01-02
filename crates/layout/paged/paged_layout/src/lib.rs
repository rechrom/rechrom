//! Schedule a sequence of pages. The container measures the page window
//! and builds the accepted page. The area resumes the document flow.
//!
//! ```
//! use paged_layout::{PageAreaEngine, PageContainerEngine, PagedLayoutEngine};
//! use layout_base::internal::layout_algorithm_set::IPagedLayoutEngine;
//!
//! let pages: Box<dyn IPagedLayoutEngine> = Box::new(PagedLayoutEngine::new(
//!     Box::new(PageContainerEngine),
//!     Box::new(PageAreaEngine),
//! ));
//! assert_eq!(pages.PerformanceOwner(), "paged_layout");
//! ```
#![allow(non_snake_case)]

mod algorithm;

use layout_base::internal::layout_algorithm_set::{validate_performance_owner, BlockAlgorithm};
pub use page_area::PageAreaEngine;
pub use page_container::{
    PageContainerAlgorithm, PageContainerEngine, PageContainerLayoutParams,
    PageContainerMeasureParams, PageContent, PageCounters, PageGeometry,
};

pub struct PagedLayoutEngine {
    container: Box<PageContainerAlgorithm>,
    area: Box<BlockAlgorithm>,
}

impl PagedLayoutEngine {
    pub fn new(container: Box<PageContainerAlgorithm>, area: Box<BlockAlgorithm>) -> Self {
        validate_performance_owner(
            "page_container",
            container.PerformanceOwner(),
            container.RootTraceName(),
        );
        validate_performance_owner("page_area", area.PerformanceOwner(), area.RootTraceName());
        Self { container, area }
    }
}

impl Default for PagedLayoutEngine {
    fn default() -> Self {
        Self::new(Box::new(PageContainerEngine), Box::new(PageAreaEngine))
    }
}
