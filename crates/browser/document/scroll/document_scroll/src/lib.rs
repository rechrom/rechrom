//! Pending scroll work for one document. The frame drains events before
//! animation callbacks and paint updates during lifecycle, independently.
#![allow(non_snake_case)]

use document_contracts::{PendingScrollUpdate, PendingScrollUpdates};
use dom::persistent_document::DOMNode;
use layout::values::Offset;
pub use scroll_events::{IScrollEventEngine, ScrollEventEngine};
use std::{cell::RefCell, rc::Rc};

// Kept: embedders can supply scroll event targeting and coalescing for a frame.
pub trait IDocumentScrollEngine {
    /// Keep the selection but never inherit another document's pending work.
    fn for_document(&self) -> Box<dyn IDocumentScrollEngine>;
    fn EventTarget(&self, scroller: &DOMNode, document_id: u64) -> Option<u64>;
    fn QueueUpdate(&self, node_id: u64, before: Offset, compositor_owned: bool);
    fn PendingUpdateCount(&self) -> usize;
    fn TakeUpdates(&self) -> PendingScrollUpdates;
    fn DropUpdate(&self, node_id: u64);
    fn EnqueueEvent(&self, node_id: u64);
    fn HasEvents(&self) -> bool;
    fn TakeEvents(&self) -> Vec<u64>;
}

pub struct DocumentScrollEngine {
    events: Rc<dyn IScrollEventEngine>,
    updates: RefCell<PendingScrollUpdates>,
    targets: RefCell<Vec<u64>>,
}

impl DocumentScrollEngine {
    pub fn new(events: Rc<dyn IScrollEventEngine>) -> Self {
        Self {
            events,
            updates: RefCell::default(),
            targets: RefCell::default(),
        }
    }
}

impl Default for DocumentScrollEngine {
    fn default() -> Self {
        Self::new(Rc::new(ScrollEventEngine))
    }
}

impl IDocumentScrollEngine for DocumentScrollEngine {
    fn for_document(&self) -> Box<dyn IDocumentScrollEngine> {
        Box::new(Self::new(self.events.clone()))
    }

    fn EventTarget(&self, scroller: &DOMNode, document_id: u64) -> Option<u64> {
        self.events.EventTarget(scroller, document_id)
    }

    /// Retain the first origin per scroller. The latest source controls the
    /// batch, including a compositor acknowledgement without any movement.
    fn QueueUpdate(&self, node_id: u64, before: Offset, compositor_owned: bool) {
        let mut pending = self.updates.borrow_mut();
        pending.compositor_owned = compositor_owned;
        if !pending
            .updates
            .iter()
            .any(|update| update.node_id == node_id)
        {
            pending
                .updates
                .push(PendingScrollUpdate { node_id, before });
        }
    }

    fn PendingUpdateCount(&self) -> usize {
        self.updates.borrow().updates.len()
    }

    fn TakeUpdates(&self) -> PendingScrollUpdates {
        self.updates.take()
    }

    /// Layout already published this offset after clamping or anchoring.
    fn DropUpdate(&self, node_id: u64) {
        self.updates
            .borrow_mut()
            .updates
            .retain(|update| update.node_id != node_id);
    }

    fn EnqueueEvent(&self, node_id: u64) {
        // Document::EnqueueScrollEventForNode (document.cc:6609-6618) calls
        // ScriptedAnimationController::EnqueuePerFrameEvent. Consult the policy
        // before borrowing the queue, then keep the first event per target.
        if !self.events.ShouldEnqueue(node_id) {
            return;
        }
        let mut targets = self.targets.borrow_mut();
        if !targets.contains(&node_id) {
            targets.push(node_id);
        }
    }

    fn HasEvents(&self) -> bool {
        !self.targets.borrow().is_empty()
    }

    fn TakeEvents(&self) -> Vec<u64> {
        self.targets.take()
    }
}
