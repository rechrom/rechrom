//! The call-scoped Document lease on Layout's lifecycle doors.
//!
//! Blink's LayoutObject holds `Member<Node> node_` and reads the node
//! directly through `GetNode()` (core/layout/layout_object.h) while
//! LocalFrameView::UpdateLayout, Document::UpdateStyleAndLayoutTree's
//! LayoutTreeBuilder and the outside inputs run on the document's sequence.
//! Rechrom's node facts live in the Document arena and its side tables, so
//! the doors that run Layout work (`LayoutEngine::Apply`, including the
//! `TreeUpdate` transaction, and `LayoutEngine::Update`) borrow the live
//! `&dom_node::Document` for exactly that call and lend it to the
//! LayoutObjects through this sequence-confined scope, as
//! `ResidentPaintSourceScope` lends the resident fragments to Paint.
//!
//! Contract: a [`LiveNode`] obtained under the lease (`LayoutObject::
//! GetDOMNode`) is valid only inside the door call that opened it; it must
//! not be stored. Outside a lease `GetDOMNode` answers None and readers keep
//! their mirror fallback until LB-3 removes it. Leases nest (a document
//! image's own engine runs inside the page's layout); each restores the
//! previous Document on drop.

use dom_node::{Node, LiveNode, PersistentDocument};
use std::cell::Cell;
use std::marker::PhantomData;

/// The Document type the lifecycle doors lease (`dom_node::Document`).
pub use dom_node::PersistentDocument as LayoutDocument;

thread_local! {
    static LEASED_DOCUMENT: Cell<*const PersistentDocument> =
        const { Cell::new(std::ptr::null()) };
}

/// The Document borrow one Layout door call holds. Neither Send nor Sync.
pub struct DocumentLease<'a> {
    previous: *const PersistentDocument,
    _document: PhantomData<&'a PersistentDocument>,
}

impl<'a> DocumentLease<'a> {
    pub fn new(document: &'a PersistentDocument) -> Self {
        let previous = LEASED_DOCUMENT.with(|leased| leased.replace(document));
        Self {
            previous,
            _document: PhantomData,
        }
    }
}

impl Drop for DocumentLease<'_> {
    fn drop(&mut self) {
        LEASED_DOCUMENT.with(|leased| leased.set(self.previous));
    }
}

/// The Document leased to the current Layout door, or None outside one.
///
/// The returned borrow is valid only while the lease that produced it is
/// open (see the module contract); callers tie it to a shorter borrow, such
/// as `&self` of the LayoutObject reading its node.
#[inline]
pub(crate) fn LeasedDocument<'a>() -> Option<&'a PersistentDocument> {
    let document = LEASED_DOCUMENT.with(Cell::get);
    // SAFETY: a non-null pointer was stored by a live `DocumentLease<'a>`,
    // whose borrow outlives every door-scoped use (module contract).
    unsafe { document.as_ref() }
}

/// `node` read in place through the leased Document, or None outside a
/// lease, for another Document's node, or for a removed node.
#[inline]
pub(crate) fn LeasedNode<'a>(node: Node) -> Option<LiveNode<'a>> {
    LeasedDocument().and_then(|document| document.GetLiveNode(node))
}

/// Whether a Layout door holds a Document lease on this sequence.
#[inline]
pub fn HasDocumentLease() -> bool {
    LEASED_DOCUMENT.with(|leased| !leased.get().is_null())
}
