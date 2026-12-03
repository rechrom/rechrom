//! Impl-side pending/active tree synchronization algorithms: commit into the
//! sync tree, activation, property pushes and the impl property-tree updates
//! (formerly the `compositor_tree_sync` package; trace category
//! `compositor.tree_sync`).
//!
//! LayerTreeHostImpl, LayerTreeImpl, TreeSynchronizer and
//! draw_property_utils run these over the shared `compositor_tree` property
//! trees. Each `*Context` trait here still has one implementation, an
//! adapter struct over the concrete LayerTreeImpl / LayerTreeHostImpl of this
//! crate; the next step inlines each algorithm into its class's methods
//! (layer_tree_impl.cc PullPropertiesFrom / PushPropertyTreesTo,
//! layer_tree_host_impl.cc ActivateSyncTree, draw_property_utils.cc) and
//! deletes the trait.

pub mod activation;
pub mod commit_properties;
pub mod commit_sync;
pub mod layer_collections;
pub mod property_push;
pub mod property_tree_update;
pub mod render_target_update;
pub mod scrollbar_opacity_sync;
