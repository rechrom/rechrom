// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/dom/node.h (class Node: a
// GarbageCollected object named by `Node*` / `Member<Node>`; NodeType,
// IsElementNode, GetDocument), element.h (class Element : public
// ContainerNode), casting.h (To<Element> / DynamicTo<Element>).
//
//! The one node handle every engine names: Blink's `Node*` and `Element*`.
//!
//! Blink has one Node object; every core, input, editing and bindings class
//! holds a pointer to it. Rechrom's nodes live in a `PersistentDocument`
//! arena, so the pointer becomes the pair (arena, node id):
//!
//! - the arena id is process-unique (`NEXT_ARENA_ID`), so two Documents
//!   never alias even when their node ids are equal, and a node keeps naming
//!   its own Document after the `DOM` owner swaps documents;
//! - the node id is stable for the node's lifetime and is never reused in
//!   its arena (`PersistentDocument::FindNodeById`).
//!
//! A handle is a plain `Copy + Eq + Hash` value, as a raw `Node*` compares by
//! address. It does not keep the node alive and carries no data of its own:
//! every fact is read from the live owner through [`Node::Index`]. The
//! `LayoutObject` and `ComputedStyle` stay separate objects reached from the
//! node, as in Blink.
//!
//! `Element` is the checked downcast: it is constructed only after an
//! element-type check against the live document (`DynamicTo<Element>`), so
//! holding one proves the node was an element when it was named.

/// Typed, local handle dereference for native DOM users. Style uses StyleIndex.
// Kept: Node owner lookup, impl in dom_node
pub trait INodeLookup {
    type Live<'a>
    where
        Self: 'a;
    fn IndexOf(&self, handle: Node) -> Option<usize>;
    fn ElementNodeAt(&self, index: usize) -> Option<Node>;
    fn Lookup(&self, handle: Node) -> Option<Self::Live<'_>>;
}

/// Blink's `Node*`: one node of one Document arena.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Node {
    // The owner: the Document arena that allocated the node.
    pub(crate) arena_id: u64,
    // The monotonic id in that arena. Zero never names a node.
    pub(crate) node_id: u64,
}

impl Node {
    /// The node's id within its Document arena (`DOMNode::Id`).
    pub fn Id(self) -> u64 {
        self.node_id
    }
    /// The identity of the Document arena that owns the node.
    pub fn ArenaId(self) -> u64 {
        self.arena_id
    }
    /// Opaque identity for source pointer-equality checks across documents.
    /// Node Id alone can be equal in distinct arenas.
    pub fn Identity(self) -> u128 {
        ((self.arena_id as u128) << 64) | self.node_id as u128
    }
    /// The node's arena index in its live owner, or None when `document` is
    /// another arena or the node is gone.
    pub fn StyleIndex(self, document: &crate::style_document::StyleDocument) -> Option<usize> {
        let root = document.Root();
        if document.Query(root).DocumentInfo().handle.ArenaId() != self.ArenaId() {
            return None;
        }
        document
            .Traverse(
                root,
                crate::style_document::StyleRelation::NodeId(self.Id()),
            )
            .First()
    }

    #[inline]
    pub fn new(arena_id: u64, node_id: u64) -> Self {
        Self { arena_id, node_id }
    }
    #[inline]
    pub fn Index(self, document: &impl INodeLookup) -> Option<usize> {
        document.IndexOf(self)
    }
    pub fn Get<D: INodeLookup>(self, document: &D) -> Option<D::Live<'_>> {
        document.Lookup(self)
    }
    pub fn IsElementNode(self, document: &impl INodeLookup) -> bool {
        self.Index(document)
            .is_some_and(|i| document.ElementNodeAt(i) == Some(self))
    }
    pub fn AsElement(self, document: &impl INodeLookup) -> Option<Element> {
        self.IsElementNode(document).then_some(Element(self))
    }
}

/// Blink's `Element*`: a [`Node`] checked to be an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Element(pub(crate) Node);

impl Element {
    #[inline]
    pub fn At(document: &impl INodeLookup, index: usize) -> Option<Self> {
        document.ElementNodeAt(index).map(Self)
    }
    /// The element as its Node base (an implicit upcast in Blink).
    pub fn AsNode(self) -> Node {
        self.0
    }
    pub fn Id(self) -> u64 {
        self.0.Id()
    }
    pub fn ArenaId(self) -> u64 {
        self.0.ArenaId()
    }
    pub fn Identity(self) -> u128 {
        self.0.Identity()
    }
    /// The element's arena index in its live owner, or None when `document`
    /// is another arena or the element is gone.
    pub fn StyleIndex(self, document: &crate::style_document::StyleDocument) -> Option<usize> {
        self.0.StyleIndex(document)
    }

    pub fn Index(self, document: &impl INodeLookup) -> Option<usize> {
        self.0.Index(document)
    }
}

impl From<Element> for Node {
    fn from(element: Element) -> Self {
        element.0
    }
}

// Blink holds `Member<Node>` / `Member<Element>` in the core/layout
// containers keyed by node (AnchorMap, snap areas, named triggers, reading
// flow nodes, display locks). A handle carries no layout-heap edge: the
// Document arena owns the node and never reuses its id, so a stale key can
// only miss. Tracing it is a no-op and it is always a live set entry.
impl foundation::Traceable for Node {
    fn Trace(&self, _visitor: &mut foundation::Visitor<'_>) {}
}
impl foundation::heap_hash_containers::StrongHeapMapKey for Node {}
impl foundation::heap_hash_containers::HeapSetEntry for Node {
    fn is_live(&self) -> bool {
        true
    }
}
impl foundation::Traceable for Element {
    fn Trace(&self, _visitor: &mut foundation::Visitor<'_>) {}
}
impl foundation::heap_hash_containers::StrongHeapMapKey for Element {}
impl foundation::heap_hash_containers::HeapSetEntry for Element {
    fn is_live(&self) -> bool {
        true
    }
}
