//! Resolve a scroller to its event target and admit one event per frame.
//! The caller owns the queue and decides when to drain it.
#![allow(non_snake_case)]
use dom::persistent_document::DOMNode;

// Kept: embedders can replace event targeting without owning paint updates.
pub trait IScrollEventEngine {
    /// The document has already resolved the scroller. None suppresses
    /// only the event. The scroller still receives its paint update.
    fn EventTarget(&self, scroller: &DOMNode, document_id: u64) -> Option<u64>;
    fn Enqueue(&self, targets: &mut Vec<u64>, node_id: u64);
}

#[derive(Default)]
pub struct ScrollEventEngine;

impl IScrollEventEngine for ScrollEventEngine {
    fn EventTarget(&self, scroller: &DOMNode, document_id: u64) -> Option<u64> {
        // The LayoutView's scroller fires at the Document.
        Some(
            if scroller.IsHTMLElement("html") || scroller.IsHTMLElement("body") {
                document_id
            } else {
                scroller.Id()
            },
        )
    }

    /// Document::EnqueueScrollEventForNode (document.cc:6609-6618)
    /// enqueues at most one event per target per frame, in arrival order.
    fn Enqueue(&self, targets: &mut Vec<u64>, node_id: u64) {
        if !targets.contains(&node_id) {
            targets.push(node_id);
        }
    }
}
