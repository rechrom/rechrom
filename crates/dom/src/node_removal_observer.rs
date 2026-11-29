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
    fn RemoveFocusedElementOfSubtree(&self, _node_id: u64, _among_children_only: bool) {}
}
