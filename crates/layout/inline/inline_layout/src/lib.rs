//! Own paragraph layout and lend a fresh LineBreaker to the selected line
//! algorithm for each attempt. Prepared runs are also used by editing.
//!
//! ```
//! use inline_layout::{IInlineLayoutEngine, InlineLayoutEngine, InlineFormattingEngine, LineLayoutEngine};
//! use std::sync::Arc;
//!
//! let engine: Arc<dyn IInlineLayoutEngine> = Arc::new(InlineLayoutEngine::new(
//!     Box::new(InlineFormattingEngine),
//!     Box::new(LineLayoutEngine),
//! ));
//! assert_eq!(engine.PerformanceOwner(), "inline_layout");
//! ```
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

mod algorithm;
mod box_state;
mod combine;
mod context;
mod line_box_fragment_builder;
mod line_info_list;
mod line_truncator;
mod line_widths;
mod logical_line_builder;
mod objects;
mod paragraph_line_breaker;
mod physical_line_box_fragment_builder;
mod quote;
mod ruby_utils;
mod score_line_break_context;
mod score_line_breaker;
mod text_fit_utils;

pub use inline_formatting::InlineFormattingEngine;
pub use layout_base::internal::layout_algorithm_set::IInlineLayoutEngine;
use layout_base::{
    box_fragment_builder, break_token, fragment_builder, fragment_items_builder,
    inline_break_token, inline_cursor, inline_items_data, layout_result, logical_box_fragment,
    logical_fragment, logical_line_container, logical_line_item, physical_box_fragment,
    physical_fragment, physical_line_box_fragment,
};
use layout_base::{
    internal::{
        inline_node::InlineNode,
        layout_algorithm_set::{
            validate_performance_owner, IInlineContainer, IInlineFormattingEngine,
            ILayoutAlgorithmEngine, InlineLayoutParams, InlineMeasureParams, ParagraphScale,
        },
        layout_block_flow::LayoutBlockFlow,
        min_max_sizes::MinMaxSizesResult,
    },
    layout_result::LayoutResult,
    offset_mapping::OffsetMapping,
};
pub use line_layout::{ILineLayoutEngine, LineLayoutEngine, LineLayoutParams};

pub struct InlineLayoutEngine {
    formatting: Box<dyn IInlineFormattingEngine>,
    lines: Box<dyn ILineLayoutEngine>,
}

impl InlineLayoutEngine {
    pub fn new(
        formatting: Box<dyn IInlineFormattingEngine>,
        lines: Box<dyn ILineLayoutEngine>,
    ) -> Self {
        validate_performance_owner(
            "line_layout",
            lines.PerformanceOwner(),
            lines.RootTraceName(),
        );
        Self { formatting, lines }
    }
}

impl Default for InlineLayoutEngine {
    fn default() -> Self {
        Self::new(Box::new(InlineFormattingEngine), Box::new(LineLayoutEngine))
    }
}

impl<'a> ILayoutAlgorithmEngine<InlineLayoutParams<'a>, InlineMeasureParams<'a>>
    for InlineLayoutEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    fn Measure(&self, params: InlineMeasureParams<'a>) -> MinMaxSizesResult {
        let _trace = browser_tracing::span("layout", "inline_layout.Measure");
        self.formatting.PrepareLayoutIfNeeded(params.node);
        self.lines.Measure(params)
    }

    // core/layout/inline/inline_node.cc:1932-1942
    fn Layout(&self, params: InlineLayoutParams<'a>) -> *const LayoutResult {
        let _trace = browser_tracing::span("layout", "inline_layout.Layout");
        self.formatting.PrepareLayoutIfNeeded(params.node);
        let mut algorithm = crate::algorithm::InlineLayoutAlgorithm::new(
            params.node.clone(),
            params.space,
            foundation::To::<crate::inline_break_token::InlineBreakToken>(params.break_token),
            params.column_spanner_path,
            params
                .context
                .cast::<crate::context::InlineChildLayoutContext>(),
        );
        algorithm.Layout(self.lines.as_ref())
    }
}

impl IInlineLayoutEngine for InlineLayoutEngine {
    // cpp: layoutng_block/block_inline_layout.cc:142-195
    fn ReuseLines(
        &self,
        node: &InlineNode,
        previous: &layout_base::physical_box_fragment::PhysicalBoxFragment,
        builder: &mut layout_base::box_fragment_builder::BoxFragmentBuilder,
        lines_until_clamp: Option<i32>,
    ) -> Option<layout_base::fragment_items_builder::AddPreviousItemsResult> {
        let _trace = browser_tracing::span("layout", "inline_layout.ReuseLines");
        let items = unsafe { previous.Items().as_ref() }.expect("previous inline items");
        layout_base::fragment_items::FragmentItems::DirtyLinesFromNeedsLayout(unsafe {
            &*node.GetLayoutBlockFlow()
        });
        let end = items.EndOfReusableItems(previous);
        debug_assert!(!end.is_null());
        if end.is_null() || std::ptr::eq(end, items.front()) {
            return None;
        }
        let max_lines = match lines_until_clamp {
            Some(lines) if lines <= 1 => return None,
            Some(lines) => (lines - 1) as u32,
            None => 0,
        };
        let items_builder = unsafe { &mut *builder.ItemsBuilder() };
        debug_assert_eq!(
            items_builder.GetWritingDirection(),
            builder.GetConstraintSpace().GetWritingDirection()
        );
        let result =
            items_builder.AddPreviousItems(previous, items, unsafe { &*end }, builder, max_lines);
        if !result.succeeded {
            debug_assert_eq!(result.used_block_size, foundation::LayoutUnit::default());
            debug_assert!(result.inline_break_token.is_null());
            return None;
        }
        Some(result)
    }

    fn LayoutParagraph(
        &self,
        container: &mut dyn IInlineContainer,
        node: &InlineNode,
        scale: Option<&ParagraphScale>,
    ) -> *const LayoutResult {
        let _trace = browser_tracing::span("layout", "inline_layout.LayoutParagraph");
        crate::context::LayoutParagraph(container, node, scale)
    }

    fn MeasureParagraphScale(
        &self,
        node: &InlineNode,
        fragment: &layout_base::physical_fragment::PhysicalFragment,
        width: foundation::LayoutUnit,
    ) -> ParagraphScale {
        crate::text_fit_utils::MeasurePerBlockScale(node, fragment, width)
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
