//! Event-handler registry query view and the `LayoutMutation::EventRegistry`
//! command values.
//!
//! `EventRegistryLayout` resolves the resident LayoutObject identity; the
//! invalidation of that identity crosses boundary 3 as
//! `LayoutMutation::EventRegistry(EventRegistryMutation::Invalidate { .. })`.

pub use layout_base::engine::event_registry::event_registry_source::{
    EventRegistryMutation, NativeEventRegistryLayout,
};

use crate::LayoutEngine;

/// Borrowed event-registry queries over the resident LayoutObject tree.
// Kept: embedders implement this query surface for their own resident state.
pub trait EventRegistryQueries {
    /// None names Window::ContentLayoutObject (the same native LayoutView).
    fn EventRegistryLayout(&self, node: Option<u64>) -> Option<NativeEventRegistryLayout>;
}

impl LayoutEngine {
    #[inline]
    pub fn EventRegistry(&self) -> &dyn EventRegistryQueries {
        self
    }
}

impl EventRegistryQueries for LayoutEngine {
    #[inline]
    fn EventRegistryLayout(&self, node: Option<u64>) -> Option<NativeEventRegistryLayout> {
        self.engine.EventRegistryLayout(node)
    }
}
