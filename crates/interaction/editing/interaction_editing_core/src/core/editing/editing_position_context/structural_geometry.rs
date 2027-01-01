//! Document and layout facts shared by structural edits and style queries.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! editing_commands_utilities.cc:866-879, composite_edit_command.cc:486-495.
use super::*;
use crate::core::editing::{
    commands::structural_editing_context::StructuralNodeFacts,
    iterators::{text_iterator, text_iterator_behavior::TextIteratorBehavior},
    plain_text_range::PlainTextRange,
};

impl EditingPositionContext<'_> {
    pub fn EnclosingBlock(&self, position: &Position<u64>, rule: Rule) -> Option<u64> {
        let mut node = position.ComputeContainerNode(self);
        while let Some(current) = node {
            if self.IsEnclosingBlock(&current) {
                return Some(current);
            }
            if rule == Rule::CannotCross && !self.IsEditableNodeValue(&current) {
                return None;
            }
            node = PositionTree::Parent(self, &current);
        }
        None
    }

    pub(crate) fn StructuralNodeFacts(&self, node: u64) -> StructuralNodeFacts {
        let document = self.document;
        let (html_element, link) = document.FindNodeById(node).map_or((false, false), |index| {
            let element = document.Node(index);
            (
                element.Type() == dom::DOMNodeType::kElement
                    && element.Namespace() == dom::DOMNamespace::kHTML,
                (element.IsHTMLElement("a") || element.IsHTMLElement("area"))
                    && element.FindAttribute("href").is_some(),
            )
        });
        let Some(layout) = self.Layout(&node) else {
            return StructuralNodeFacts {
                special_element: html_element && link,
                richly_editable: dom_values::editable::IsRichlyEditable(
                    &dom::persistent_document::DOMEditableFacts(document),
                    node,
                    Default::default(),
                ),
                ..Default::default()
            };
        };
        let facts = layout.EditingParagraphLayoutFacts();
        let inline = layout.EditingInlineAdjustmentFacts();
        let text = layout.EditingTextFacts(0, false);
        StructuralNodeFacts {
            has_layout: true,
            special_element: html_element && (link || facts.display_table || facts.is_floating),
            list_item: layout.EditingIsListItem(),
            richly_editable: layout.EditingCaretFacts().used_user_modify
                == style_values::EUserModify::kReadWrite,
            insignificant_text: facts
                .text
                .as_ref()
                .is_some_and(|text| !text.has_inline_fragments && text.resolved_text_length == 0),
            block: facts.is_enclosing_block,
            block_flow: layout.EditingIsBlockFlow(),
            inline: inline.is_inline,
            table_cell: facts.table_cell,
            table_structure: facts.is_table_structure_node,
            br: facts.br,
            atomic_block: facts.is_rendered_as_non_inline_table_image_or_hr,
            preserve_breaks: !facts.collapse_breaks,
            preserve_spaces: facts.preserve_white_spaces,
            visible: facts.visible,
            caret_min: text.as_ref().map_or(0, |text| text.caret_min_offset),
            caret_max: text.as_ref().map_or_else(
                || self.LastDOMOffsetForEditing(&node),
                |text| text.caret_max_offset,
            ),
        }
    }
}

// editing_utilities.cc:1561-1587,1632-1648. Indexing visible positions
// and restoring a moved paragraph use different text iterator behaviors.
fn VisibleIndexBehavior() -> TextIteratorBehavior {
    let mut behavior = TextIteratorBehavior::AllVisiblePositionsRangeLengthBehavior();
    behavior.SetSuppressesExtraNewlineEmission(true);
    behavior
}

impl EditingPositionContext<'_> {
    pub(crate) fn IndexForVisiblePosition(&self, position: &Position<u64>) -> Option<(u64, usize)> {
        let visible = VisiblePosition::Create(
            self,
            PositionWithAffinity {
                position: position.clone(),
                affinity: TextAffinity::Downstream,
            },
        );
        let p = visible.DeepEquivalent();
        let node = self.Index(p.AnchorNode()?)?;
        let scope = self
            .document
            .ContainingShadowRoot(node)
            .or_else(|| self.document.DocumentElement())?;
        let scope = self.document.Node(scope).Id();
        let index = text_iterator::RangeLength(
            self,
            &Position::FirstPositionInNode(scope),
            &p.ToOffsetInAnchor(self),
            VisibleIndexBehavior(),
        );
        Some((scope, index))
    }

    pub(crate) fn VisiblePositionForIndex(
        &self,
        scope: u64,
        index: usize,
    ) -> Option<Position<u64>> {
        self.PositionForTextIndex(scope, index, VisibleIndexBehavior())
    }

    pub(crate) fn MovingParagraphPositionForIndex(&self, index: usize) -> Option<Position<u64>> {
        let root = self.document.Node(self.document.DocumentElement()?).Id();
        self.PositionForTextIndex(
            root,
            index,
            TextIteratorBehavior::EmitsObjectReplacementCharacterBehavior(),
        )
    }

    fn PositionForTextIndex(
        &self,
        scope: u64,
        index: usize,
        behavior: TextIteratorBehavior,
    ) -> Option<Position<u64>> {
        let index = index.try_into().ok()?;
        let range = text_ranges::CreateRangeWithBehavior(
            self,
            scope,
            PlainTextRange {
                start: index,
                end: index,
            },
            behavior,
        )?;
        Some(
            VisiblePosition::Create(
                self,
                PositionWithAffinity {
                    position: Position::new(range.start.node_id, range.start.offset),
                    affinity: TextAffinity::Downstream,
                },
            )
            .IntoDeepEquivalent(),
        )
    }
}
