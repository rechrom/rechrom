use layout_base::{
    internal::{
        inline_node::InlineNode,
        layout_algorithm_set::{
            validate_performance_owner, IInlineContainer, IInlineFormattingEngine,
            ILayoutAlgorithmEngine, ILineLayoutEngine, InlineLayoutParams, InlineMeasureParams,
            ParagraphScale,
        },
        layout_block_flow::LayoutBlockFlow,
        min_max_sizes::MinMaxSizesResult,
    },
    layout_result::LayoutResult,
    offset_mapping::OffsetMapping,
};

pub struct InlineFormattingEngine {
    lines: Box<dyn ILineLayoutEngine>,
}

impl InlineFormattingEngine {
    pub fn new(lines: Box<dyn ILineLayoutEngine>) -> Self {
        validate_performance_owner(
            "line_layout",
            lines.PerformanceOwner(),
            lines.RootTraceName(),
        );
        Self { lines }
    }
}

impl Default for InlineFormattingEngine {
    fn default() -> Self {
        Self::new(Box::new(line_layout::LineLayoutEngine))
    }
}

impl<'a> ILayoutAlgorithmEngine<InlineLayoutParams<'a>, InlineMeasureParams<'a>>
    for InlineFormattingEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    // cpp: layoutng_inline/assembly.cc:21-28
    fn Layout(&self, params: InlineLayoutParams<'a>) -> *const LayoutResult {
        let _trace = browser_tracing::span("layout", "inline_formatting.Layout");
        self.PrepareLayoutIfNeeded(params.node);
        self.lines.Layout(params)
    }

    fn Measure(&self, params: InlineMeasureParams<'a>) -> MinMaxSizesResult {
        let _trace = browser_tracing::span("layout", "inline_formatting.Measure");
        self.PrepareLayoutIfNeeded(params.node);
        self.lines.Measure(params)
    }
}

impl ILineLayoutEngine for InlineFormattingEngine {
    fn ReuseLines(
        &self,
        node: &InlineNode,
        previous: &layout_base::physical_box_fragment::PhysicalBoxFragment,
        builder: &mut layout_base::box_fragment_builder::BoxFragmentBuilder,
        lines_until_clamp: Option<i32>,
    ) -> Option<layout_base::fragment_items_builder::AddPreviousItemsResult> {
        self.lines
            .ReuseLines(node, previous, builder, lines_until_clamp)
    }

    fn LayoutParagraph(
        &self,
        container: &mut dyn IInlineContainer,
        node: &InlineNode,
        scale: Option<&ParagraphScale>,
    ) -> *const LayoutResult {
        self.lines.LayoutParagraph(container, node, scale)
    }

    fn MeasureParagraphScale(
        &self,
        node: &InlineNode,
        fragment: &layout_base::physical_fragment::PhysicalFragment,
        width: foundation::LayoutUnit,
    ) -> ParagraphScale {
        self.lines.MeasureParagraphScale(node, fragment, width)
    }
}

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
        crate::node::InlineNodePrepareLayoutIfNeeded(node);
    }

    fn GetOffsetMapping(&self, block: *mut LayoutBlockFlow) -> *const OffsetMapping {
        let _trace = browser_tracing::span("layout", "inline_formatting.GetOffsetMapping");
        crate::node::InlineNodeGetOffsetMapping(block)
    }
}
