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

// cpp: layoutng_inline/assembly.cc:38-42
fn CreateBlockRubyObject(
    creation: &LayoutObjectCreation<'_>,
    _style: &ComputedStyle,
) -> *mut LayoutObject {
    MakeGarbageCollected(LayoutRubyAsBlock::new(creation.node)) as *mut LayoutObject
}

// cpp: layoutng_inline/assembly.cc:44-48
fn CreateInlineObject(
    creation: &LayoutObjectCreation<'_>,
    _style: &ComputedStyle,
) -> *mut LayoutObject {
    MakeGarbageCollected(LayoutInline::new(creation.node)) as *mut LayoutObject
}

// cpp: layoutng_inline/assembly.cc:50-54
fn CreateLineBreakObject(
    creation: &LayoutObjectCreation<'_>,
    _style: &ComputedStyle,
) -> *mut LayoutObject {
    MakeGarbageCollected(LayoutBR::new(creation.node)) as *mut LayoutObject
}

// cpp: layoutng_inline/assembly.cc:56-60
// Text::CreateTextLayoutObject: `LayoutText(this, data())`.
fn CreateTextObject(
    creation: &LayoutObjectCreation<'_>,
    _style: &ComputedStyle,
) -> *mut LayoutObject {
    MakeGarbageCollected(LayoutText::new(creation.node, creation.text.clone())) as *mut LayoutObject
}

// cpp: layoutng_inline/assembly.cc:62-66
fn CreateWordBreakObject(
    creation: &LayoutObjectCreation<'_>,
    _style: &ComputedStyle,
) -> *mut LayoutObject {
    MakeGarbageCollected(LayoutWordBreak::new(creation.node)) as *mut LayoutObject
}

// cpp: layoutng_inline/assembly.cc:68-79
fn UpdateInlineStyle(
    block: &mut LayoutBlockFlow,
    old_style: *const ComputedStyle,
    new_style: &ComputedStyle,
) {
    block.SetNeedsCollectInlines();
    if !old_style.is_null()
        && unsafe { &*old_style }.InitialLetter().IsNormal() != new_style.InitialLetter().IsNormal()
    {
        let parent = block.Parent();
        if !parent.is_null() {
            unsafe { &mut *parent }.SetNeedsCollectInlines();
        }
    }
}

// cpp: layoutng_inline/assembly.cc:81-91
fn UpdateAnonymousTextCombineStyle(child: &mut LayoutObject, builder: &mut ComputedStyleBuilder) {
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
fn AdjustCombinedTextStyle(builder: &mut ComputedStyleBuilder) {
    AdjustStyleForCombinedText(builder);
}

fn TextFragmentSelectionFacts(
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
fn IsTextFragmentSelected(text: &LayoutText) -> bool {
    debug_assert!(text.IsTextFragment());
    layout_text_is_selected(text)
}

fn AdjustTextCombineBoundingBox(object: &LayoutObject, rect: &PhysicalRect) -> PhysicalRect {
    debug_assert!(object.IsLayoutTextCombine());
    unsafe { &*To::<LayoutTextCombine>(object) }.AdjustRectForBoundingBox(rect)
}

fn RecalcTextCombineContentsInkOverflow(object: &LayoutObject, cursor: *const ()) -> PhysicalRect {
    debug_assert!(object.IsLayoutTextCombine());
    debug_assert!(!cursor.is_null());
    unsafe { &*To::<LayoutTextCombine>(object) }
        .RecalcContentsInkOverflow(unsafe { &*cursor.cast::<InlineCursor>() })
}

// cpp: layoutng_inline/assembly.h:4-4
// cpp: layoutng_inline/assembly.cc:95-112
pub fn Register(registry: &mut LayoutRegistry) {
    registry.objects.block_ruby = Some(std::sync::Arc::new(CreateBlockRubyObject));
    registry.objects.inline_box = Some(std::sync::Arc::new(CreateInlineObject));
    registry.objects.inline_line_break = Some(std::sync::Arc::new(CreateLineBreakObject));
    registry.objects.inline_text = Some(std::sync::Arc::new(CreateTextObject));
    registry.objects.insert_inline_text_child = Some(InsertInlineTextChild);
    registry.objects.inline_word_break = Some(std::sync::Arc::new(CreateWordBreakObject));
    registry.objects.update_inline_style = Some(UpdateInlineStyle);
    registry.objects.update_anonymous_text_combine_style = Some(UpdateAnonymousTextCombineStyle);
    registry.objects.adjust_combined_text_style = Some(AdjustCombinedTextStyle);
    registry.objects.is_text_fragment_selected = Some(IsTextFragmentSelected);
    registry.objects.text_fragment_selection_facts = Some(TextFragmentSelectionFacts);
    registry.objects.adjust_text_combine_bounding_box = Some(AdjustTextCombineBoundingBox);
    registry.objects.recalc_text_combine_contents_ink_overflow =
        Some(RecalcTextCombineContentsInkOverflow);
    registry.algorithms.inline = Some(std::sync::Arc::new(InlineLayoutEngine));
}
