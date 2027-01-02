//! Measure one printable page and assemble its border, page area and
//! margin boxes. The caller supplies the accepted content and counters.
//!
//! ```
//! use page_container::{PageContainerAlgorithm, PageContainerEngine};
//!
//! let page: Box<PageContainerAlgorithm> = Box::new(PageContainerEngine);
//! assert_eq!(page.PerformanceOwner(), "page_container");
//! ```
#![allow(non_snake_case)]

mod algorithm;
mod counters;
mod geometry;
mod margin_sizes;
mod margins;

pub use counters::PageCounters;
use foundation::{AtomicString, Persistent, WritingMode};
pub use geometry::PageGeometry;
use layout_base::{
    internal::{
        block_node::BlockNode, layout_algorithm_set::ILayoutAlgorithmEngine,
        layout_input::PrintParams,
    },
    layout_result::LayoutResult,
    physical_box_fragment::PhysicalBoxFragment,
};
use layout_style::style::computed_style::ComputedStyle;

pub type PageContainerAlgorithm = dyn for<'a> ILayoutAlgorithmEngine<
    PageContainerLayoutParams<'a>,
    PageContainerMeasureParams<'a>,
    *const LayoutResult,
    PageGeometry,
>;

/// The page node carries the current attempt's resolved style. Without
/// a page style the sheet comes directly from the print settings.
pub struct PageContainerMeasureParams<'a> {
    pub index: usize,
    pub print: &'a PrintParams,
    pub document_mode: WritingMode,
    pub styled_page: Option<&'a BlockNode>,
}

/// A count pass keeps the entire positioned border box of the original page.
pub enum PageContent<'a> {
    Area(&'a LayoutResult),
    ExistingBorder(&'a PhysicalBoxFragment),
}

/// One accepted page. The document owns the anonymous page objects and
/// the caller lends its counter context for the duration of this call.
pub struct PageContainerLayoutParams<'a> {
    pub index: usize,
    pub name: AtomicString,
    pub document: &'a BlockNode,
    pub node: BlockNode,
    pub style: Option<&'a Persistent<ComputedStyle>>,
    pub geometry: PageGeometry,
    pub content: PageContent<'a>,
    pub counters: &'a mut PageCounters,
}

#[derive(Default)]
pub struct PageContainerEngine;
