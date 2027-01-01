//! Pair inline object construction with one formatting engine. Block lends
//! its line callback to the formatter that owns the paragraph context.
//!
//! ```
//! use inline_layout::{InlineLayoutEngine, InlineFormattingEngine, IInlineLayoutEngine};
//! use std::sync::Arc;
//!
//! let engine: Arc<dyn IInlineLayoutEngine> =
//!     Arc::new(InlineLayoutEngine::new(Box::new(InlineFormattingEngine::default())));
//! assert_eq!(engine.PerformanceOwner(), "inline_layout");
//! ```
#![allow(non_snake_case)]

mod combine;
mod objects;
mod quote;

pub use inline_formatting::{InlineFormattingEngine, LineLayoutEngine};
pub use layout_base::internal::layout_algorithm_set::IInlineLayoutEngine;
use layout_base::{
    box_fragment_builder::BoxFragmentBuilder,
    fragment_items_builder::AddPreviousItemsResult,
    internal::{
        inline_node::InlineNode,
        layout_algorithm_set::{
            validate_performance_owner, IInlineContainer, IInlineFormattingEngine,
            ILayoutAlgorithmEngine, ILineLayoutEngine, InlineAlgorithm, InlineLayoutParams,
            InlineMeasureParams, ParagraphScale,
        },
        layout_block_flow::LayoutBlockFlow,
        min_max_sizes::MinMaxSizesResult,
    },
    layout_result::LayoutResult,
    offset_mapping::OffsetMapping,
    physical_box_fragment::PhysicalBoxFragment,
    physical_fragment::PhysicalFragment,
};

pub struct InlineLayoutEngine {
    formatting: Box<InlineAlgorithm>,
}

impl InlineLayoutEngine {
    pub fn new(formatting: Box<InlineAlgorithm>) -> Self {
        validate_performance_owner(
            "inline_formatting",
            formatting.PerformanceOwner(),
            formatting.RootTraceName(),
        );
        Self { formatting }
    }
}

impl Default for InlineLayoutEngine {
    fn default() -> Self {
        Self::new(Box::new(InlineFormattingEngine::default()))
    }
}

impl IInlineLayoutEngine for InlineLayoutEngine {}

impl<'a> ILayoutAlgorithmEngine<InlineLayoutParams<'a>, InlineMeasureParams<'a>>
    for InlineLayoutEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    fn Measure(&self, params: InlineMeasureParams<'a>) -> MinMaxSizesResult {
        let _trace = browser_tracing::span("layout", "inline_layout.Measure");
        self.formatting.Measure(params)
    }

    fn Layout(&self, params: InlineLayoutParams<'a>) -> *const LayoutResult {
        let _trace = browser_tracing::span("layout", "inline_layout.Layout");
        self.formatting.Layout(params)
    }
}

impl ILineLayoutEngine for InlineLayoutEngine {
    fn ReuseLines(
        &self,
        node: &InlineNode,
        previous: &PhysicalBoxFragment,
        builder: &mut BoxFragmentBuilder,
        lines_until_clamp: Option<i32>,
    ) -> Option<AddPreviousItemsResult> {
        self.formatting
            .ReuseLines(node, previous, builder, lines_until_clamp)
    }

    fn LayoutParagraph(
        &self,
        container: &mut dyn IInlineContainer,
        node: &InlineNode,
        scale: Option<&ParagraphScale>,
    ) -> *const LayoutResult {
        self.formatting.LayoutParagraph(container, node, scale)
    }

    fn MeasureParagraphScale(
        &self,
        node: &InlineNode,
        fragment: &PhysicalFragment,
        width: foundation::LayoutUnit,
    ) -> ParagraphScale {
        self.formatting.MeasureParagraphScale(node, fragment, width)
    }
}

impl IInlineFormattingEngine for InlineLayoutEngine {
    fn TryUpdateText(
        &self,
        text: &mut layout_base::internal::layout_text::LayoutText,
        replacement: &foundation::String,
        diff: &layout_base::internal::text_diff_range::TextDiffRange,
    ) -> bool {
        self.formatting.TryUpdateText(text, replacement, diff)
    }

    fn PrepareLayoutIfNeeded(&self, node: &InlineNode) {
        self.formatting.PrepareLayoutIfNeeded(node);
    }

    fn GetOffsetMapping(&self, block: *mut LayoutBlockFlow) -> *const OffsetMapping {
        self.formatting.GetOffsetMapping(block)
    }
}
