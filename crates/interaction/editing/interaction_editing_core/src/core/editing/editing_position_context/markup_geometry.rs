//! Borrow placement facts for the text fragment before allocating DOM nodes.
use super::*;
use crate::core::editing::serializers::serialization;
impl EditingPositionContext<'_> {
    /// CreateFragmentFromText reads the original ordered start before
    /// cloning any block. The caller creates DOM nodes after the borrow.
    pub(crate) fn FragmentFromTextContext(
        &self,
        selection: DOMSelection,
        default_paragraph_separator: crate::core::editing::editor::EditorParagraphSeparator,
    ) -> Option<serialization::TextFragmentContext<u64>> {
        let (start, _, _) = self.OrderedDOMPositions(selection)?;
        let first = text_offset_mapping::NodeAsRangeFirstNode(self, &start);
        let preserve_newlines = first
            .filter(|node| self.Layout(node).is_some())
            .or_else(|| start.AnchorNode().copied())
            .filter(|node| self.Layout(node).is_some())
            .and_then(|node| self.Index(&node))
            .and_then(|node| self.document.ResolvedStyleFor(node))
            .and_then(|style| style.ComputedStyle())
            .is_some_and(|style| style.ShouldPreserveBreaks());
        let block = first.and_then(|node| {
            self.EnclosingBlock(&Position::FirstPositionInNode(node), Rule::CanCross)
        });
        let root = self.RootEditableElementOf(&start);
        let enclosing_block_to_clone = block.filter(|node| {
            Some(*node) != root && self.Index(node).is_some_and(|index| {
                let n = self.document.Node(index);
                !n.IsHTMLElement("body") && !n.IsHTMLElement("html")
            })
        });
        let mut node = *start.AnchorNode()?;
        if self.IsDisplayInsideTable(&node) {
            node = PositionTree::Parent(self, &node)?;
        }
        let richly_editable = dom_values::editable::IsRichlyEditable(
            &dom::persistent_document::DOMEditableFacts(self.document), node, Default::default(),
        );
        Some(serialization::TextFragmentContext {
            richly_editable,
            preserve_newlines,
            enclosing_block_to_clone,
            default_paragraph_separator,
        })
    }
}
