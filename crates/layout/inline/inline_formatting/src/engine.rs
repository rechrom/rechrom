use layout_base::{
    internal::{
        inline_node::InlineNode,
        layout_algorithm_set::{
            IInlineContainer, IInlineFormattingEngine, ILayoutAlgorithmEngine, InlineLayoutParams,
            InlineMeasureParams, ParagraphScale,
        },
        layout_block_flow::LayoutBlockFlow,
        min_max_sizes::MinMaxSizesResult,
    },
    layout_result::LayoutResult,
    offset_mapping::OffsetMapping,
};

#[derive(Default)]
pub struct InlineFormattingEngine;

impl<'a> ILayoutAlgorithmEngine<InlineLayoutParams<'a>, InlineMeasureParams<'a>>
    for InlineFormattingEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    // cpp: layoutng_inline/assembly.cc:21-28
    fn Layout(&self, params: InlineLayoutParams<'a>) -> *const LayoutResult {
        let _trace = browser_tracing::span("layout", "inline_formatting.Layout");
        crate::node::InlineNodeLayout(
            params.node,
            params.space,
            params.break_token,
            params.column_spanner_path,
            params.context,
        )
    }

    // cpp: layoutng_inline/assembly.cc:30-36
    fn Measure(&self, params: InlineMeasureParams<'a>) -> MinMaxSizesResult {
        let _trace = browser_tracing::span("layout", "inline_formatting.Measure");
        crate::node::InlineNodeComputeMinMaxSizes(
            params.node,
            params.writing_mode,
            params.space,
            params.float_input,
        )
    }
}

impl IInlineFormattingEngine for InlineFormattingEngine {
    fn PrepareLayoutIfNeeded(&self, node: &InlineNode) {
        crate::node::InlineNodePrepareLayoutIfNeeded(node);
    }

    // cpp: layoutng_block/block_inline_layout.cc:142-195
    fn ReuseLines(
        &self,
        node: &InlineNode,
        previous: &layout_base::physical_box_fragment::PhysicalBoxFragment,
        builder: &mut layout_base::box_fragment_builder::BoxFragmentBuilder,
        lines_until_clamp: Option<i32>,
    ) -> Option<layout_base::fragment_items_builder::AddPreviousItemsResult> {
        let _trace = browser_tracing::span("layout", "inline_formatting.ReuseLines");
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
        let _trace = browser_tracing::span("layout", "inline_formatting.LayoutParagraph");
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

    fn GetOffsetMapping(&self, block: *mut LayoutBlockFlow) -> *const OffsetMapping {
        let _trace = browser_tracing::span("layout", "inline_formatting.GetOffsetMapping");
        crate::node::InlineNodeGetOffsetMapping(block)
    }
}
