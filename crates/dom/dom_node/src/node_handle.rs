//! Native lookup of shared node handles, with the arena check before lookup.
use crate::{DOMNodeType, PersistentDocument};
pub use style_contracts::node_handle::{Element, INodeLookup, Node};

impl INodeLookup for PersistentDocument {
    type Live<'a> = crate::LiveNode<'a>;
    #[inline]
    fn IndexOf(&self, handle: Node) -> Option<usize> {
        if handle.ArenaId() != self.ArenaId() {
            return None;
        }
        self.FindNodeById(handle.Id())
    }
    #[inline]
    fn ElementNodeAt(&self, index: usize) -> Option<Node> {
        (self.Node(index).Type() == DOMNodeType::kElement).then(|| self.NodeHandle(index))
    }
    #[inline]
    fn Lookup(&self, handle: Node) -> Option<crate::LiveNode<'_>> {
        self.GetLiveNode(handle)
    }
}

impl PersistentDocument {
    /// The `Element` handle for the node at `index`, or None when it is not
    /// an element (`DynamicTo<Element>` over `NodeHandle`).
    pub fn ElementHandle(&self, index: usize) -> Option<Element> {
        Element::At(self, index)
    }
}
