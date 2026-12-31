//! The frame's notifications at Document's canonical removal stages.
//!
//! Chromium: core/dom/document.cc:5788-5822,6431-6478;
//! core/dom/container_node.cc:982-993,1105-1125;
//! core/input/event_handler.h:87-95.

use crate::persistent_document::PersistentDocument;

/// The document calls `NodeWillBeRemoved` once for the connected subtree root
/// after Range's pre-removal fixup and before tree/slot identities change.
/// Implementations may inspect the borrowed live document and update retained
/// input state, but must not invoke script or retain the document borrow.
pub trait DocumentNodeRemovalObserver {
    fn NodeWillBeRemoved(&self, document: &PersistentDocument, node: usize);

    /// Document::HoveredElementDetached / ActiveChainNodeDetached
    /// (document.cc:5857-5881). The document has adjusted its targets.
    /// The observer may post a task but must not re-enter the document.
    fn UserActionTargetsDetached(&self, _document: &PersistentDocument, _hovered: bool) {}

    /// Element::RemovedFrom calls EventHandler::ElementRemoved after the node
    /// has left the connected tree. This is distinct from the pre-unlink
    /// NodeWillBeRemoved callback above.
    fn ElementRemoved(&self, _document: &PersistentDocument, _node: usize) {}

    /// Document::RemoveFocusedElementOfSubtree (document.cc:5788-5822).
    /// ContainerNode::RemoveChild calls it for the child before
    /// WillRemoveChild (container_node.cc:982), RemoveChildren for the
    /// container with `among_children_only` (container_node.cc:1122).
    /// Unlike the two callbacks above, the document holds no borrow here:
    /// clearing focus dispatches blur and focusout synchronously, and their
    /// listeners may mutate the tree (the caller re-checks the parent).
    /// A mutation applied from a script turn runs this step through its
    /// `MutationFocusTurn` instead; this callback covers the others.
    fn RemoveFocusedElementOfSubtree(&self, _node_id: u64, _among_children_only: bool) {}

    /// Document::NotifyUpdateCharacterData (SynchronousMutationObserver::
    /// DidUpdateCharacterData), from CharacterData::DidModifyData after the
    /// connected node's data replaced `old_length` units at `offset` with
    /// `new_length` units. The document holds its borrow.
    fn DidUpdateCharacterData(
        &self,
        _document: &PersistentDocument,
        _node: usize,
        _offset: usize,
        _old_length: usize,
        _new_length: usize,
    ) {
    }

    /// Document::DidSplitTextNode (SynchronousMutationObserver::
    /// DidSplitTextNode), from Text::splitText after the connected `old` node
    /// was truncated and its new next sibling inserted.
    fn DidSplitTextNode(&self, _document: &PersistentDocument, _old: usize) {}

    /// Document::DidMergeTextNodes (SynchronousMutationObserver::
    /// DidMergeTextNodes), from Text::MergeNextSiblingNodesIfPossible after
    /// `merged` took `removed`'s data at `old_length` and before `removed`
    /// (child `removed_index` of their parent) leaves the tree.
    fn DidMergeTextNodes(
        &self,
        _document: &PersistentDocument,
        _merged: usize,
        _removed: usize,
        _removed_index: usize,
        _old_length: usize,
    ) {
    }
}

/// The turn that applies one DOM mutation, lent by its caller for that
/// mutation only. ContainerNode::RemoveChild runs
/// Document::RemoveFocusedElementOfSubtree inside the caller's script
/// context: when script removes the focused element or an ancestor, the
/// blur/focusout/DOMFocusOut listeners run synchronously, nested in that call
/// (container_node.cc:982, document.cc:5788-5822). A caller with a script
/// turn implements this to run the frame's focus step with the turn's
/// listeners in scope; for a Document observed by a frame the document calls
/// it in place of the observer's `RemoveFocusedElementOfSubtree`, with no
/// borrow held.
pub trait MutationFocusTurn {
    fn RemoveFocusedElementOfSubtree(&mut self, node_id: u64, among_children_only: bool);
}
