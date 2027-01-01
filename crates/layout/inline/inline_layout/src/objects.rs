//! Construction and style changes on the resident inline objects.
use crate::combine::{
    AdjustStyleForCombinedText, AdjustStyleForTextCombine, InsertInlineTextChild,
};
use crate::InlineLayoutEngine;
use foundation::{MakeGarbageCollected, PhysicalRect, To};
use layout_base::{
    inline_cursor::InlineCursor,
    internal::{
        layout_block_flow::LayoutBlockFlow,
        layout_inline::LayoutInline,
        layout_object::LayoutObject,
        layout_object_factory_set::{
            IInlineLayoutObjectEngine, ILayoutObjectFactory, LayoutObjectCreation,
            TextFragmentSelectionFacts,
        },
        layout_text::{layout_text_members::layout_text_is_selected, LayoutText},
        layout_text_combine::LayoutTextCombine,
        selection_state::SelectionState,
    },
    layout_br::LayoutBR,
    layout_counter::LayoutCounter,
    layout_quote::{LayoutQuote, QuoteType},
    layout_ruby_as_block::LayoutRubyAsBlock,
    layout_text_fragment::LayoutTextFragment,
    layout_word_break::LayoutWordBreak,
};
use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};

impl ILayoutObjectFactory for InlineLayoutEngine {
    fn Create(
        &self,
        creation: &LayoutObjectCreation<'_>,
        style: &ComputedStyle,
    ) -> *mut LayoutObject {
        use layout_base::internal::layout_input::NodeKind;
        if let Some(counter) = creation.counter {
            debug_assert!(creation.kind == NodeKind::kText && creation.style_generated);
            return MakeGarbageCollected(LayoutCounter::new(counter)).cast();
        }
        match creation.kind {
            // core/style/content_data.cc:102-107, layout/list/list_marker.cc:327-332.
            // Page content and marker fragments own their generated text.
            NodeKind::kText if creation.style_generated
                && (style.IsPageMarginBox()
                    || unsafe { creation.parent.as_ref() }.is_some_and(|p| p.IsListMarker())) =>
            {
                LayoutTextFragment::Create(None, creation.text, 0, creation.text.length() as i32).cast()
            }
            NodeKind::kText => {
                // FirstLetterPseudoElement::AttachFirstLetterTextLayoutObjects
                // (first_letter_pseudo_element.cc:477-520), LayoutTextFragment::
                // Create / OriginalText (layout_text_fragment.cc:55-73,105-112).
                if let Some(part) = creation.first_letter {
                    let (start, length) = if part.remaining {
                        (part.split, creation.text.length() - part.split)
                    } else {
                        (0, part.split)
                    };
                    let mut fragment = LayoutTextFragment::new(
                        creation.node, creation.text, start as i32, length as i32,
                    );
                    fragment.SetFirstLetterPseudoElement(Some(part.pseudo));
                    fragment.SetIsRemainingTextLayoutObject(part.remaining);
                    return MakeGarbageCollected(fragment).cast();
                }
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
impl IInlineLayoutObjectEngine for InlineLayoutEngine {
    fn CreateQuote(&self, kind: QuoteType) -> *mut LayoutQuote {
        MakeGarbageCollected(LayoutQuote::new(kind))
    }

    fn UpdateQuoteText(&self, quote: &mut LayoutQuote) {
        crate::quote::UpdateText(quote);
    }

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

    fn TextFragmentSelectionFacts(&self, text: &LayoutText) -> TextFragmentSelectionFacts {
        let fragment = unsafe { &*To::<LayoutTextFragment>(text) };
        // The associated real Text node: its LayoutObject's selection state
        // (Node::GetLayoutObject) and its CharacterData length in UTF-16 units.
        let node = fragment.AssociatedTextNode();
        let state = node
            .and_then(|n| unsafe {
                layout_base::internal::layout_object::LayoutObjectFromNode(n).as_ref()
            })
            .map_or(SelectionState::kNone, |o| o.GetSelectionState());
        TextFragmentSelectionFacts {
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
