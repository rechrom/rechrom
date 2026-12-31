//! Impl-side pending/active tree synchronization algorithms: commit into the
//! sync tree, activation, property pushes and the impl property-tree updates
//! (formerly the `compositor_tree_sync` package; trace category
//! `compositor.tree_sync`).
//!
//! The scheduler enters the selected engine once per action. The host lends
//! the sync tree under the protected commit lease, then separately lends its
//! active and pending trees at activation. No tree crosses the engine boundary.

pub(crate) mod activation;
pub mod commit_properties;
pub(crate) mod commit_sync;
pub mod layer_collections;
pub mod property_push;
pub mod property_tree_update;
pub mod render_target_update;
pub mod scrollbar_opacity_sync;

pub use crate::cc::trees::layer_tree_host_impl::ActivationContext;
pub use crate::cc::trees::layer_tree_impl::CommitContext;

/// One impl-sequence instance handles both directions of tree synchronization.
/// Commit can target the active tree directly. Activation can run without a
/// pending tree. The scheduler and ProxyImpl own the two actions independently.
// Kept: cc::LayerTreeImpl::PullPropertiesFrom and LayerTreeHostImpl::ActivateSyncTree.
pub trait ITreeSyncEngine {
    fn Commit(&self, context: CommitContext);
    fn Activate(&self, context: ActivationContext);
}

/// Chromium's commit and activation order over the current host's live trees.
pub struct TreeSyncEngine;

impl ITreeSyncEngine for TreeSyncEngine {
    fn Commit(&self, mut context: CommitContext) {
        commit_sync::PullCommitIntoSyncTree(&mut context);
    }

    fn Activate(&self, mut context: ActivationContext) {
        activation::ActivateSyncTree(&mut context);
    }
}
