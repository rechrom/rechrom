//! The sequence-scoped Document lease Layout's readers resolve nodes through.
//!
//! Blink's LayoutObject holds `Member<Node> node_` and reads the node
//! directly through `GetNode()` (core/layout/layout_object.h) whenever it
//! runs on the document's sequence: LocalFrameView::UpdateLayout,
//! Document::UpdateStyleAndLayoutTree's LayoutTreeBuilder, the outside
//! inputs, PrePaint and Paint (LocalFrameView::UpdateLifecyclePhases,
//! local_frame_view.cc:2315), and the synchronous readers (hit testing,
//! geometry, scroll, selection and intersection queries). Rechrom's node
//! facts live in the Document arena and its side tables, so every caller
//! that runs Layout or reads LayoutObjects borrows the live
//! `&dom_node::Document` and lends it to the LayoutObjects through this
//! sequence-confined scope, as `ResidentPaintSourceScope` lends the resident
//! fragments to Paint:
//!
//! - UpdateTree, UpdateFrame, UpdateScroll and UpdatePaintInputs borrow
//!   the document for one call. The lifecycle owns the lease across
//!   Layout() and any subsequent PreparePaint(), using WithPageStyles for printing.
//! - `PaintEngine::Update` leases the Documents its input names (the root
//!   LayoutView's and every painted child LocalFrameView's) for the call.
//! - Synchronous readers outside a door (the Page's reads over
//!   `LayoutEngine::Query` / `Fragments`, a document image's paint)
//!   open a [`DocumentLease`] over the Document they borrow, or a
//!   [`HeldDocumentLease`] that keeps the `RefCell<DOM>` guard itself.
//!
//! Several Documents may be leased at once (a page and its same-Page child
//! frames in one Paint, a document image's engine inside the page's layout):
//! [`LeasedNode`] resolves a node through the leased Document whose arena
//! owns it, and [`LeasedDocument`] answers the innermost lease (the Document
//! the current door attaches). Leases may close in any order.
//!
//! Contract: a [`LiveNode`] obtained under a lease (`LayoutObject::
//! GetNode`) is valid only while that lease is open; it must not be
//! stored. Outside a lease `GetNode` answers None.

use dom_node::{LiveNode, Node, PersistentDocument};
use foundation::{AtomicString, Persistent};
use layout_style::style::{
    computed_style::ComputedStyle,
    counter_style::CounterStyle,
    page_style::{IPageStyleResolver, PageMarginsStyle},
};
use std::cell::{Ref, RefCell};
use std::marker::PhantomData;

/// The leased Document's lifecycle (Document::Lifecycle()), which the
/// lifecycle owners past Layout advance themselves: PrePaint and Paint move
/// it through kInPrePaint .. kPaintClean (LocalFrameView::
/// RunPrePaintLifecyclePhase / RunPaintLifecyclePhase).
pub use dom_node::document_lifecycle::{DocumentLifecycle, LifecycleState};
/// The Document type the lifecycle doors lease (`dom_node::Document`).
pub use dom_node::PersistentDocument as LayoutDocument;

#[derive(Clone, Copy)]
struct Lease {
    document: *const PersistentDocument,
    // Only WithPageStyles can install a non-null pointer. It borrows a
    // local trait reference for the duration of that synchronous call.
    pages: *const (),
}

thread_local! {
    // The open leases on this sequence, innermost last. Usually one entry;
    // a Paint over child frames or a nested document image adds a few.
    static LEASED_DOCUMENTS: RefCell<Vec<Lease>> =
        const { RefCell::new(Vec::new()) };
}

fn OpenLease(document: *const PersistentDocument, pages: *const ()) {
    LEASED_DOCUMENTS.with(|leased| leased.borrow_mut().push(Lease { document, pages }));
}

fn CloseLease(document: *const PersistentDocument, pages: *const ()) {
    LEASED_DOCUMENTS.with(|leased| {
        let mut leased = leased.borrow_mut();
        if let Some(position) = leased
            .iter()
            .rposition(|open| open.document == document && open.pages == pages)
        {
            leased.remove(position);
        }
    });
}

/// The Document borrow one Layout door call, Paint update or read holds.
/// Neither Send nor Sync.
pub struct DocumentLease<'a> {
    document: *const PersistentDocument,
    _document: PhantomData<&'a PersistentDocument>,
}

impl<'a> DocumentLease<'a> {
    pub fn new(document: &'a PersistentDocument) -> Self {
        let document = document as *const PersistentDocument;
        OpenLease(document, std::ptr::null());
        Self {
            document,
            _document: PhantomData,
        }
    }
}

impl Drop for DocumentLease<'_> {
    fn drop(&mut self) {
        CloseLease(self.document, std::ptr::null());
    }
}

/// A [`DocumentLease`] that owns the shared borrow guard of the Document's
/// `RefCell<DOM>` owner for as long as the lease is open, so a reader can
/// lease the Document in one binding.
pub struct HeldDocumentLease<'a> {
    document: *const PersistentDocument,
    // Released after `Drop::drop` closed the lease.
    _guard: Ref<'a, PersistentDocument>,
}

impl<'a> HeldDocumentLease<'a> {
    pub fn new(guard: Ref<'a, PersistentDocument>) -> Self {
        // The guard points into the RefCell, so the address stays fixed
        // while the guard (moved into the lease) lives.
        let document = &*guard as *const PersistentDocument;
        OpenLease(document, std::ptr::null());
        Self {
            document,
            _guard: guard,
        }
    }

    /// Lease the Document of `dom` unless a caller up the stack holds it
    /// mutably (it is changing the DOM); then None leaves the read without
    /// a lease instead of panicking.
    pub fn TryNew(dom: &'a RefCell<dom_node::DOM>) -> Option<Self> {
        let guard = dom.try_borrow().ok()?;
        Some(Self::new(Ref::map(guard, dom_node::DOM::GetDocument)))
    }
}

impl Drop for HeldDocumentLease<'_> {
    fn drop(&mut self) {
        CloseLease(self.document, std::ptr::null());
    }
}

/// The innermost Document leased on this sequence, or None outside a lease.
///
/// The returned borrow is valid only while the lease that produced it is
/// open (see the module contract); callers tie it to a shorter borrow, such
/// as `&self` of the LayoutObject reading its node.
#[inline]
pub(crate) fn LeasedDocument<'a>() -> Option<&'a PersistentDocument> {
    let document = LEASED_DOCUMENTS
        .with(|leased| leased.borrow().last().copied())?
        .document;
    // SAFETY: the pointer was stored by a live lease whose borrow outlives
    // every lease-scoped use (module contract).
    unsafe { document.as_ref() }
}

/// `node` read in place through the leased Document whose arena owns it, or
/// None outside a lease, for a Document no open lease names, or for a
/// removed node.
#[inline]
pub(crate) fn LeasedNode<'a>(node: Node) -> Option<LiveNode<'a>> {
    let arena = node.ArenaId();
    let document = LEASED_DOCUMENTS.with(|leased| {
        leased
            .borrow()
            .iter()
            .rev()
            .map(|entry| entry.document)
            // SAFETY: as in `LeasedDocument`.
            .find(|document| unsafe { &**document }.ArenaId() == arena)
    })?;
    // SAFETY: as in `LeasedDocument`.
    unsafe { &*document }.GetLiveNode(node)
}

/// Whether a Document lease is open on this sequence.
#[inline]
pub fn HasDocumentLease() -> bool {
    LEASED_DOCUMENTS.with(|leased| !leased.borrow().is_empty())
}

/// The page cascade is lent only to a paginated update. The guard cannot
/// leave the call or be forgotten by its caller, including during unwind.
pub fn WithPageStyles<R>(
    document: &PersistentDocument,
    styles: &dyn IPageStyleResolver,
    update: impl FnOnce() -> R,
) -> R {
    struct Guard(Lease);
    impl Drop for Guard {
        fn drop(&mut self) {
            CloseLease(self.0.document, self.0.pages);
        }
    }
    let pages = std::ptr::from_ref(&styles).cast::<()>();
    OpenLease(document, pages);
    let _guard = Guard(Lease { document, pages });
    update()
}

/// Return only a rooted result. Neither the borrowed print inputs nor
/// the selector and cascade services can escape this document lease.
pub fn StyleForPage(index: usize, name: &AtomicString) -> Option<Persistent<ComputedStyle>> {
    WithPageResolver(|styles| styles.StyleForPage(index, name))
}

pub fn StyleForPageMargins(
    index: usize,
    name: &AtomicString,
    page: &Persistent<ComputedStyle>,
) -> Option<PageMarginsStyle> {
    WithPageResolver(|styles| styles.StyleForPageMargins(index, name, page))
}

pub(crate) fn CounterStyleForPage(name: &AtomicString) -> Option<Persistent<CounterStyle>> {
    WithPageResolver(|styles| styles.FindCounterStyle(name)).flatten()
}

fn WithPageResolver<R>(resolve: impl FnOnce(&dyn IPageStyleResolver) -> R) -> Option<R> {
    let lease = LEASED_DOCUMENTS.with(|stack| stack.borrow().last().copied())?;
    // SAFETY: WithPageStyles keeps the trait reference on the stack
    // through this call. Nested leases shadow it and restore it on drop.
    let styles = unsafe { lease.pages.cast::<&dyn IPageStyleResolver>().as_ref() }?;
    Some(resolve(*styles))
}
