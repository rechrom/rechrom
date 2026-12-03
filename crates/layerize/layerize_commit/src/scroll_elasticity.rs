//! The LayerTreeHostImpl facet scroll_elasticity_utils.cc reads
//! (cc/trees/scroll_elasticity_utils.cc:11-25). The ScrollTree queries are
//! the resident ScrollTree's own methods (`super::property_tree::ScrollTree`).
// Kept: impl family (compositor plan). Implemented by the compositor's
// LayerTreeHostImpl and its elasticity policies.
pub trait LayerTreeHostImpl {
    fn CommitsToActiveTree(&self) -> bool;
}
