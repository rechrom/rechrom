//! Transient facts emitted by canonical DOM mutations for Document's editing
//! supplements. A consumer must drain these at the synchronous outer
//! mutation boundary. Hosts without a consumer can disable the queue.
use super::*;
#[derive(Clone, Debug)]
pub enum DocumentEditingMutation {
    /// Document.cc:6490-6518, after canonical child/hidden-attribute change.
    FragmentAnchorContentChanged { document: crate::Node },
    /// Element::DidChangeIsInCanvasSubtree, cc:4502-4507.
    ElementCanvasSubtreeChanged { node: u64, in_canvas: bool },
    /// Source Element::RemovedFrom -> UndoStack (conditionally) and Editor.
    EditorElementRemoved { node: u64, had_undo_stack: bool },

    /// Source Document::DidUpdateCharacterData -> DocumentMarkerController.
    CharacterDataReplaced {
        document: crate::Node,
        node: u64,
        offset: usize,
        old_length: usize,
        new_length: usize,
        text: CharacterData,
        marker_mutation: dom_values::editing_marker_scope::MarkerMutationKind,
    },
}
impl PersistentDocument {
    pub(super) fn RecordFragmentAnchorContentChanged(&mut self) {
        let document = self.RootHandle();
        if let Some(queue) = &mut self.editing_mutations {
            queue.push(DocumentEditingMutation::FragmentAnchorContentChanged { document });
        }
    }
    pub fn TakeEditingMutations(&mut self) -> Vec<DocumentEditingMutation> {
        self.editing_mutations.as_mut().map(std::mem::take).unwrap_or_default()
    }
    pub(super) fn RecordEditingCharacterDataReplacement(
        &mut self,
        node: usize,
        offset: usize,
        old_length: usize,
        new_length: usize,
    ) {
        if self.editing_mutations.is_none() || self.Node(node).Type() != DOMNodeType::kText {
            return;
        }
        let change = DocumentEditingMutation::CharacterDataReplaced {
            document: self.NodeDocumentHandle(node),
            node: self.Node(node).Id(),
            offset,
            old_length,
            new_length,
            text: self.CharacterDataUTF16(node),
            marker_mutation: dom_values::editing_marker_scope::SuggestionMarkerReplacementScope::CurrentMutationKind(),
        };
        self.editing_mutations.as_mut().unwrap().push(change);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unobserved_edits_release_prior_text_across_navigation() {
        let initial = DOM::new_in(MemoryAllocator::new("DOM")).WithoutEditingMutationQueue();
        let next = initial.NewNavigationDocument();
        for mut dom in [initial, next] {
            let document = dom.GetDocumentMut();
            let node = document.CreateTextUTF16(&[97]);
            let root = document.CreateElementDefault(DOMNamespace::kHTML, "html".into());
            document.AppendChild(document.Root(), root);
            document.AppendChild(root, node);
            document.ReplaceDataUTF16(node, 0, 1, &[98]).unwrap();
            let previous = Rc::downgrade(&document.CharacterDataUTF16(node));
            document.ReplaceDataUTF16(node, 0, 1, &[99]).unwrap();
            assert!(previous.upgrade().is_none());
            assert_eq!(document.CharacterDataUTF16Slice(node), &[99]);
            document.Remove(node);
            assert!(document.TakeEditingMutations().is_empty());
        }
    }

    #[test]
    fn compound_character_data_facts_retain_each_primitive_text_and_scope() {
        let mut document = PersistentDocument::new();
        let node = document.CreateTextUTF16(&[98, 97, 100]);
        document.TakeEditingMutations();
        let first_text = {
            let _replacement =
                dom_values::editing_marker_scope::SuggestionMarkerReplacementScope::new();
            document.ReplaceDataUTF16(node, 3, 0, &[120]).unwrap();
            document.CharacterDataUTF16(node)
        };
        document.ReplaceDataUTF16(node, 3, 1, &[33]).unwrap();
        let facts = document.TakeEditingMutations();
        let [DocumentEditingMutation::CharacterDataReplaced {
            text: first,
            marker_mutation: first_kind,
            ..
        }, DocumentEditingMutation::CharacterDataReplaced {
            text: second,
            marker_mutation: second_kind,
            ..
        }] = facts.as_slice()
        else {
            panic!("two original primitive callbacks");
        };
        assert!(Rc::ptr_eq(first, &first_text));
        assert_eq!(first.as_ref(), &[98, 97, 100, 120]);
        assert_eq!(second.as_ref(), &[98, 97, 100, 33]);
        assert_eq!(
            *first_kind,
            dom_values::editing_marker_scope::MarkerMutationKind::SuggestionReplacement
        );
        assert_eq!(
            *second_kind,
            dom_values::editing_marker_scope::MarkerMutationKind::Ordinary
        );
    }
}
