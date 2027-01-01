use layout_base::{
    internal::{
        inline_node::InlineNode, layout_algorithm_set::IInlineFormattingEngine,
        layout_block_flow::LayoutBlockFlow,
    },
    offset_mapping::OffsetMapping,
};

#[derive(Default)]
pub struct InlineFormattingEngine;

impl IInlineFormattingEngine for InlineFormattingEngine {
    fn TryUpdateText(
        &self,
        text: &mut layout_base::internal::layout_text::LayoutText,
        replacement: &foundation::String,
        diff: &layout_base::internal::text_diff_range::TextDiffRange,
    ) -> bool {
        let _trace = browser_tracing::span("layout", "inline_formatting.TryUpdateText");
        crate::editing::InlineNodeSetTextWithOffset(text, replacement, diff)
    }

    fn PrepareLayoutIfNeeded(&self, node: &InlineNode) {
        let _trace = browser_tracing::span("layout", "inline_formatting.PrepareLayoutIfNeeded");
        crate::node::InlineNodePrepareLayoutIfNeeded(node);
    }

    fn GetOffsetMapping(&self, block: *mut LayoutBlockFlow) -> *const OffsetMapping {
        let _trace = browser_tracing::span("layout", "inline_formatting.GetOffsetMapping");
        crate::node::InlineNodeGetOffsetMapping(block)
    }
}
