//! Resolve a scroller to its event target and admit one event per frame.
//! The caller owns the queue and decides when to drain it.
#![allow(non_snake_case)]
use dom::DOM;
use std::{cell::RefCell, rc::Rc};

// Kept: embedders can replace event targeting without owning paint updates.
pub trait IScrollEventEngine {
    fn EventTarget(&self, owner: &Rc<RefCell<DOM>>, node_id: u64) -> Option<u64>;
    fn Enqueue(&self, targets: &mut Vec<u64>, node_id: u64);
}

#[derive(Default)]
pub struct ScrollEventEngine;

impl IScrollEventEngine for ScrollEventEngine {
    fn EventTarget(&self, owner: &Rc<RefCell<DOM>>, node_id: u64) -> Option<u64> {
        dom::document_mutation::ScrollEventTarget(owner, node_id)
    }

    /// Document::EnqueueScrollEventForNode (document.cc:6609-6618)
    /// enqueues at most one event per target per frame, in arrival order.
    fn Enqueue(&self, targets: &mut Vec<u64>, node_id: u64) {
        if !targets.contains(&node_id) {
            targets.push(node_id);
        }
    }
}
