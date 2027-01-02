//! Chromium DOM reference changes, independent of JS engine or GC placement.
//! cpp: Node::Trace, ContainerNode::Trace, Element::Trace, ShadowRoot::Trace.
use std::{cell::RefCell, rc::Weak};

#[derive(Clone, Debug)]
pub enum NodeReferenceChange {
    Object {
        id: u64,
        document_root: bool,
    },
    /// HTMLImageElement::HasPendingActivity (html_image_element.h:126-128).
    ImageActivity {
        id: u64,
        pending: bool,
    },
    OwnerDocument {
        node: u64,
        document: u64,
    },
    /// Element::AttachAttrNodeToElement / DetachAttrNodeFromElementWithValue.
    /// A pending reference change must not keep an otherwise dead Attr alive.
    Attr {
        element: u64,
        attr: Weak<crate::persistent_document::attr::Attr>,
        attached: bool,
    },
    Child {
        parent: u64,
        child: u64,
        attached: bool,
    },
    Shadow {
        host: u64,
        root: u64,
    },
    Template {
        owner: u64,
        content: u64,
    },
}
#[derive(Default)]
pub struct NodeReferenceQueue {
    pending: RefCell<Vec<NodeReferenceChange>>,
}
impl NodeReferenceQueue {
    pub fn TakeChanges(&self) -> Vec<NodeReferenceChange> {
        std::mem::take(&mut *self.pending.borrow_mut())
    }
    #[inline]
    pub fn HasChanges(&self) -> bool {
        !self.pending.borrow().is_empty()
    }
    pub(super) fn push(&self, change: NodeReferenceChange) {
        self.pending.borrow_mut().push(change);
    }
}
pub(super) type NodeReferenceObservers = std::rc::Rc<RefCell<Vec<Weak<NodeReferenceQueue>>>>;

pub(super) fn notify(observers: &NodeReferenceObservers, change: NodeReferenceChange) {
    for observer in observers.borrow().iter() {
        if let Some(queue) = observer.upgrade() {
            queue.push(change.clone());
        }
    }
}
