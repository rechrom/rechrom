//! Resolve a scroller to its event target and decide which notifications to admit.
//! The caller owns the queue and decides when to drain it.
#![allow(non_snake_case)]
use dom::persistent_document::DOMNode;

// Kept: embedders can replace event targeting without owning paint updates.
pub trait IScrollEventEngine {
    /// The document has already resolved the scroller. None suppresses
    /// only the event. The scroller still receives its paint update.
    fn EventTarget(&self, scroller: &DOMNode, document_id: u64) -> Option<u64>;

    /// Applies to direct notifications as well as resolved scrollers. Accept
    /// every target by default. The document owns per-frame deduplication.
    fn ShouldEnqueue(&self, _node_id: u64) -> bool {
        true
    }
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
}
