// C++: layoutng_inline/assembly.h/.cc.
// The inline registration is owned by this package. Concrete object constructors
// and InlineNode::Layout remain in their source-owned modules and must be
// linked in the shared LayoutNG/inline assembly before enabling this module.
#![allow(non_snake_case)]

use crate::inline_cursor::InlineCursor;
use crate::layout_result::LayoutResult;
use foundation::{MakeGarbageCollected, PhysicalRect, To};
use layout_base::internal::layout_block_flow::LayoutBlockFlow;
use layout_base::internal::layout_inline::LayoutInline;
use layout_base::internal::layout_object::LayoutObject;
use layout_base::internal::layout_object_factory_set::LayoutObjectCreation;
use layout_base::internal::layout_text::LayoutText;
use layout_base::internal::layout_text_combine::LayoutTextCombine;
use layout_base::internal::min_max_sizes::MinMaxSizesResult;
use layout_base::internal::selection_state::SelectionState;
use layout_base::internal::text_combine_style_service::{
    AdjustStyleForCombinedText, AdjustStyleForTextCombine,
};
use layout_base::layout_registry::LayoutRegistry;
use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};
use std::sync::Arc;

use crate::layout_br::LayoutBR;
use crate::layout_ruby_as_block::LayoutRubyAsBlock;
use crate::layout_word_break::LayoutWordBreak;
use crate::text_combine_tree::InsertInlineTextChild;
use layout_base::internal::layout_text::layout_text_members::layout_text_is_selected;
use layout_base::internal::{
    inline_node::InlineNode, layout_algorithm_set::IInlineFormattingEngine,
};
use layout_base::offset_mapping::OffsetMapping;

use layout_base::internal::layout_algorithm_set::{
    IInlineContainer, ILayoutAlgorithmEngine, InlineLayoutParams, InlineMeasureParams,
    ParagraphScale,
};

pub struct InlineLayoutEngine;

impl<'a> ILayoutAlgorithmEngine<InlineLayoutParams<'a>, InlineMeasureParams<'a>>
    for InlineLayoutEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        "layout_algo_inline"
    }

    // cpp: layoutng_inline/assembly.cc:21-28
    fn Layout(&self, params: InlineLayoutParams<'a>) -> *const LayoutResult {
        let _trace = browser_tracing::span("layout", "layout_algo_inline.Layout");
        crate::inline_node::InlineNodeLayout(
            params.node,
            params.space,
            params.break_token,
            params.column_spanner_path,
            params.context,
        )
    }

    // cpp: layoutng_inline/assembly.cc:30-36
    fn Measure(&self, params: InlineMeasureParams<'a>) -> MinMaxSizesResult {
        let _trace = browser_tracing::span("layout", "layout_algo_inline.Measure");
        crate::inline_node::InlineNodeComputeMinMaxSizes(
            params.node,
            params.writing_mode,
            params.space,
            params.float_input,
        )
    }
}

impl IInlineFormattingEngine for InlineLayoutEngine {
    fn PrepareLayoutIfNeeded(&self, node: &InlineNode) {
        crate::inline_node::InlineNodePrepareLayoutIfNeeded(node);
    }

    // cpp: layoutng_block/block_inline_layout.cc:142-195
    fn ReuseLines(
        &self,
        node: &InlineNode,
        previous: &layout_base::physical_box_fragment::PhysicalBoxFragment,
        builder: &mut layout_base::box_fragment_builder::BoxFragmentBuilder,
        lines_until_clamp: Option<i32>,
    ) -> Option<layout_base::fragment_items_builder::AddPreviousItemsResult> {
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
        crate::inline_child_layout_context::LayoutParagraph(container, node, scale)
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
        crate::inline_node::InlineNodeGetOffsetMapping(block)
    }
}

impl layout_base::internal::layout_object_factory_set::ILayoutObjectFactory for InlineLayoutEngine {
    fn Create(
        &self,
        creation: &LayoutObjectCreation<'_>,
        style: &ComputedStyle,
    ) -> *mut LayoutObject {
        use layout_base::internal::layout_input::NodeKind;
        match creation.kind {
            NodeKind::kText => {
                MakeGarbageCollected(LayoutText::new(creation.node, creation.text.clone())).cast()
            }
            NodeKind::kLineBreak => MakeGarbageCollected(LayoutBR::new(creation.node)).cast(),
            NodeKind::kWordBreak => {
                MakeGarbageCollected(LayoutWordBreak::new(creation.node)).cast()
            }
            _ if style.Display() == style_values::EDisplay::kBlockRuby => {
                MakeGarbageCollected(LayoutRubyAsBlock::new(creation.node)).cast()
            }
            _ => MakeGarbageCollected(LayoutInline::new(creation.node)).cast(),
        }
    }
}
impl layout_base::internal::layout_object_factory_set::IInlineLayoutObjectEngine
    for InlineLayoutEngine
{
    fn InsertInlineTextChild(
        &self,
        parent: &mut LayoutObject,
        child: &mut LayoutObject,
        before: *mut LayoutObject,
    ) -> bool {
        InsertInlineTextChild(parent, child, before)
    }
    // cpp: layoutng_inline/assembly.cc:68-79
    fn UpdateInlineStyle(
        &self,
        block: &mut LayoutBlockFlow,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
    ) {
        block.SetNeedsCollectInlines();
        if !old_style.is_null()
            && unsafe { &*old_style }.InitialLetter().IsNormal()
                != new_style.InitialLetter().IsNormal()
        {
            let parent = block.Parent();
            if !parent.is_null() {
                unsafe { &mut *parent }.SetNeedsCollectInlines();
            }
        }
    }

    // cpp: layoutng_inline/assembly.cc:81-91
    fn UpdateAnonymousTextCombineStyle(
        &self,
        child: &mut LayoutObject,
        builder: &mut ComputedStyleBuilder,
    ) {
        if !LayoutTextCombine::IsSupportedMode(builder.GetWritingMode()) {
            let first_child = child.SlowFirstChild();
            debug_assert!(
                unsafe { &*first_child }.IsBR()
                    || unsafe { &*To::<LayoutText>(first_child) }.IsWordBreak()
                    || unsafe { &*first_child }.DOMNodeHandle().is_none()
            );
            return;
        }
        AdjustStyleForTextCombine(builder);
    }

    // cpp: core/css/resolver/style_adjuster.cc:414-431
    fn AdjustCombinedTextStyle(&self, builder: &mut ComputedStyleBuilder) {
        AdjustStyleForCombinedText(builder);
    }

    fn TextFragmentSelectionFacts(
        &self,
        text: &LayoutText,
    ) -> layout_base::internal::layout_object_factory_set::TextFragmentSelectionFacts {
        let fragment = unsafe { &*To::<crate::layout_text_fragment::LayoutTextFragment>(text) };
        // The associated real Text node: its LayoutObject's selection state
        // (Node::GetLayoutObject) and its CharacterData length in UTF-16 units.
        let node = fragment.AssociatedTextNode();
        let state = node
            .and_then(|n| unsafe {
                layout_base::internal::layout_object::LayoutObjectFromNode(n).as_ref()
            })
            .map_or(SelectionState::kNone, |o| o.GetSelectionState());
        layout_base::internal::layout_object_factory_set::TextFragmentSelectionFacts {
            node_length: node.map(|n| n.DataUTF16().len() as u32),
            state,
            start: fragment.Start(),
            length: fragment.FragmentLength(),
        }
    }
    fn IsTextFragmentSelected(&self, text: &LayoutText) -> bool {
        debug_assert!(text.IsTextFragment());
        layout_text_is_selected(text)
    }

    fn AdjustTextCombineBoundingBox(
        &self,
        object: &LayoutObject,
        rect: &PhysicalRect,
    ) -> PhysicalRect {
        debug_assert!(object.IsLayoutTextCombine());
        unsafe { &*To::<LayoutTextCombine>(object) }.AdjustRectForBoundingBox(rect)
    }

    fn RecalcTextCombineContentsInkOverflow(
        &self,
        object: &LayoutObject,
        cursor: &InlineCursor,
    ) -> PhysicalRect {
        debug_assert!(object.IsLayoutTextCombine());

        unsafe { &*To::<LayoutTextCombine>(object) }.RecalcContentsInkOverflow(cursor)
    }
}

// cpp: layoutng_inline/assembly.h:4-4
// cpp: layoutng_inline/assembly.cc:95-112
pub fn Register(registry: &mut LayoutRegistry) {
    let inline = Arc::new(InlineLayoutEngine);
    registry.objects.inline = Some(inline.clone());
    registry.algorithms.inline = Some(inline);
}
