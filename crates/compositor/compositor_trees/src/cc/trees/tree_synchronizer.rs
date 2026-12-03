// Translation status: complete
// Copyright 2011 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: cc/trees/tree_synchronizer.h:1-45; cc/trees/tree_synchronizer.cc:1-27.
//
// TreeSynchronizer works on the concrete cc classes: the pending/active
// LayerTreeImpl, its OwnedLayerImplList of LayerImpls (`CompositorLayer`, the
// most-derived LayerImpl owner) and, for the main-thread commit, the main
// cc::Layers of ThreadUnsafeCommitState (`LayerBorrow`) walked inside the
// protected commit sequence through `MainSynchronizationContext`.
#[cfg(debug_assertions)]
use super::property_ids::kInvalidPropertyNodeId;
use super::{
    commit_state::{CommitState, ThreadUnsafeCommitState},
    layer_tree_impl::{LayerTreeContext, LayerTreeImpl},
};
use compositor_layers::cc::layers::layer_impl::context::LayerImplOwner;
use crate::cc::trees::layer_tree_impl::services::LayerTreeLayerContext;
use crate::cc::layers::layer_collections::OwnedLayerImplList;
use crate::runtime::layer::CompositorLayer;
use crate::runtime::layer_context::WithLayerContext;
use crate::runtime::layer_context::WithLayerSyncContext;
use crate::runtime::layer_factory::WithLayerImplFactory;
use crate::runtime::sync::MainSynchronizationContext;
#[cfg(debug_assertions)]
use layerize_commit::{
    cc::layers::layer::{LayerBorrow, LayerContext as MainLayerContext},
    MainPropertyTrees,
};
use layerize_commit::main_callbacks::SynchronizationTrace;

// Source: cc/trees/tree_synchronizer.cc:30-37.
#[cfg(debug_assertions)]
fn AssertValidMainPropertyTreeIndices(
    layer: &LayerBorrow,
    trees: &MainPropertyTrees,
    c: &MainLayerContext<'_>,
) {
    layer.WithSourceRef(c, |layer, c| {
        let layer = layer.base();
        debug_assert!(layer.transform_tree_index_is_valid(trees, c));
        debug_assert!(layer.effect_tree_index_is_valid(trees, c));
        debug_assert!(layer.clip_tree_index_is_valid(trees, c));
        debug_assert!(layer.scroll_tree_index_is_valid(trees, c));
    });
}
// Source: cc/trees/tree_synchronizer.cc:39-45.
#[cfg(debug_assertions)]
fn AssertValidPropertyTreeIndices(layer: &CompositorLayer) {
    debug_assert_ne!(layer.transform_tree_index(), kInvalidPropertyNodeId);
    debug_assert_ne!(layer.effect_tree_index(), kInvalidPropertyNodeId);
    debug_assert_ne!(layer.clip_tree_index(), kInvalidPropertyNodeId);
    debug_assert_ne!(layer.impl_base().scroll_tree_index(), kInvalidPropertyNodeId);
}
// Source: cc/trees/tree_synchronizer.cc:47-53.
#[cfg(debug_assertions)]
fn LayerHasValidPropertyTreeIndices(layer: &CompositorLayer) -> bool {
    layer.transform_tree_index() != kInvalidPropertyNodeId
        && layer.effect_tree_index() != kInvalidPropertyNodeId
        && layer.clip_tree_index() != kInvalidPropertyNodeId
        && layer.impl_base().scroll_tree_index() != kInvalidPropertyNodeId
}
// Source: cc/trees/tree_synchronizer.cc:55-61.
#[cfg(debug_assertions)]
fn LayerWillPushProperties(tree: &LayerTreeImpl, layer: &CompositorLayer) -> bool {
    tree.LayersThatShouldPushProperties()
        .any(|l| l.id() == layer.id())
        || tree.picture_layers().any(|l| l.base().id() == layer.id())
}
// Source: cc/trees/tree_synchronizer.h:18-41.
// The source deletes construction; an uninhabited Rust type has no constructor.
pub enum TreeSynchronizer {}
impl TreeSynchronizer {
    // Source: cc/trees/tree_synchronizer.cc:66-100 (SynchronizeTrees from the
    // main thread's CommitState / ThreadUnsafeCommitState into the pending
    // tree). The main layers are the ThreadUnsafeCommitState layer list,
    // walked with LayerListConstIterator inside the protected sequence.
    pub fn SynchronizeTrees(
        commit: &mut CommitState,
        unsafe_state: &ThreadUnsafeCommitState,
        pending: &mut LayerTreeImpl,
        tree_context: &mut LayerTreeContext<'_>,
        main: &mut MainSynchronizationContext<'_, '_>,
    ) {
        #[cfg(not(debug_assertions))]
        let _ = &commit;
        #[cfg(debug_assertions)]
        main.ForEachMainLayer(unsafe_state, |layer, c| {
            AssertValidMainPropertyTreeIndices(layer, &commit.property_trees, c);
        });
        main.TraceScope("TreeSynchronizer::SynchronizeTrees", None);
        let mut recycle = pending.DetachLayers();
        let mut new_layers = OwnedLayerImplList::<CompositorLayer>::new();
        new_layers.reserve(unsafe_state.num_layers());
        main.ForEachMainLayer(unsafe_state, |sync, c| {
            let id = sync.WithSourceRef(c, |layer, _| layer.base().id());
            let layer = match recycle.ReleaseLayer(id) {
                Some(layer) => layer,
                // Layer::CreateLayerImpl(LayerTreeImpl*): the pending tree is
                // lent as the LayerImplFactory of the most-derived override.
                None => WithLayerImplFactory(pending, tree_context, |factory| {
                    sync.WithSource(c, |layer, c| layer.CreateLayerImpl(factory, c))
                }),
            };
            new_layers.push_back(layer);
        });
        pending.SwapLayers(new_layers);
        pending.DestroyDetachedLayers(recycle, tree_context);
        #[cfg(debug_assertions)]
        for layer in pending.begin() {
            debug_assert!(
                LayerHasValidPropertyTreeIndices(layer)
                    || commit
                        .layer_ids_that_should_push_properties
                        .contains(&layer.id())
            );
        }
    }
    // Source: cc/trees/tree_synchronizer.cc:102-135 (SynchronizeTrees from the
    // pending tree into the active tree at activation).
    pub fn SynchronizeTreesFromPending(
        pending: &LayerTreeImpl,
        active: &mut LayerTreeImpl,
        tree_context: &mut LayerTreeContext<'_>,
    ) {
        #[cfg(debug_assertions)]
        for layer in pending.begin() {
            AssertValidPropertyTreeIndices(layer);
        }
        tree_context
            .host
            .DrawServices()
            .TraceScope("TreeSynchronizer::SynchronizeTrees", None);
        let mut recycle = active.DetachLayers();
        let mut new_layers = OwnedLayerImplList::<CompositorLayer>::new();
        new_layers.reserve(pending.num_layers());
        for sync in pending.begin() {
            let layer = match recycle.ReleaseLayer(sync.id()) {
                Some(layer) => layer,
                None => crate::runtime::layer::CreateLayerImpl(sync, active, tree_context),
            };
            new_layers.push_back(layer);
        }
        active.SwapLayers(new_layers);
        active.DestroyDetachedLayers(recycle, tree_context);
        #[cfg(debug_assertions)]
        for layer in active.begin() {
            debug_assert!(
                LayerHasValidPropertyTreeIndices(layer)
                    || LayerWillPushProperties(
                        pending,
                        pending.LayerById(layer.id()).expect("pending layer")
                    )
            );
        }
    }
    // Source: cc/trees/tree_synchronizer.cc:137-153 (PushLayerProperties from
    // the pending tree into the active tree).
    pub fn PushLayerPropertiesFromPending(
        pending: &mut LayerTreeImpl,
        active: &mut LayerTreeImpl,
        tree_context: &mut LayerTreeContext<'_>,
    ) {
        // The original `auto layers = ...` copies a vector of pointers. This is the
        // same identity list, not a layer/tree snapshot; every mutation reborrows the
        // resident source and target owners.
        let layers: Vec<i32> = pending
            .LayersThatShouldPushProperties()
            .map(|l| l.id())
            .collect();
        let count = layers.len();
        tree_context.host.DrawServices().TraceScope(
            "TreeSynchronizer::PushLayerPropertiesTo.Active",
            Some(count),
        );
        for id in layers {
            WithLayerSyncContext(
                pending,
                active,
                tree_context,
                id,
                |source, source_context, target, target_context| {
                    source.MovePropertiesToActiveLayer(target, source_context, target_context);
                    source.ResetChangeTracking();
                },
            );
        }
        pending.ClearLayersThatShouldPushProperties();
    }
    // Source: cc/trees/tree_synchronizer.cc:155-169 (PushLayerProperties from
    // the main thread: Layer::PushPropertiesTo of every main layer in
    // CommitState::layer_ids_that_should_push_properties into its LayerImpl).
    // `_discardable_image_updates` belongs to the caller's following
    // CommitPendingRasterSource phase, not to this walk.
    pub fn PushLayerProperties(
        commit: &mut CommitState,
        unsafe_state: &ThreadUnsafeCommitState,
        tree: &mut LayerTreeImpl,
        tree_context: &mut LayerTreeContext<'_>,
        main: &mut MainSynchronizationContext<'_, '_>,
        _discardable_image_updates: &mut Vec<i32>,
    ) {
        main.TraceScope(
            "TreeSynchronizer::PushLayerPropertiesTo.Main",
            Some(commit.layer_ids_that_should_push_properties.len()),
        );
        // Reborrow the live ordered set at each step so the callback can receive its
        // canonical CommitState &mut. Under the source iterator's validity contract,
        // this visits exactly the same ids in the same order without copying the set.
        let mut previous = None;
        loop {
            let next = match previous {
                None => commit
                    .layer_ids_that_should_push_properties
                    .iter()
                    .next()
                    .copied(),
                Some(id) => commit
                    .layer_ids_that_should_push_properties
                    .range((std::ops::Bound::Excluded(id), std::ops::Bound::Unbounded))
                    .next()
                    .copied(),
            };
            let Some(id) = next else {
                break;
            };
            let source = unsafe_state.LayerById(id).expect("main layer");
            main.WithMainLayer(&source, |source, c| {
                // Native main Layer target setters use the same resident target
                // tree split as every Create/Push path; the layer stays in storage.
                let layer_id = source.WithSourceRef(c, |layer, _| layer.base().id());
                WithLayerContext(tree, tree_context, layer_id, |target, target_context| {
                    target_context.WithBase(|impl_context| {
                        source.WithSource(c, |layer, c| {
                            layer.PushPropertiesTo(target, commit, c, impl_context)
                        })
                    });
                });
            });
            previous = Some(id);
        }
    }
    // Source: cc/trees/tree_synchronizer.cc:171-186.
    pub fn SynchronizeLayerOrder(order: &[i32], tree: &mut LayerTreeImpl) -> Result<(), String> {
        let mut recycle = tree.DetachLayers();
        let mut new_layers = OwnedLayerImplList::<CompositorLayer>::new();
        new_layers.reserve(order.len());
        for &id in order {
            let Some(layer) = recycle.ReleaseLayer(id) else {
                return Err("Invalid or duplicate layer ID".into());
            };
            new_layers.push_back(layer);
        }
        tree.SwapLayers(new_layers);
        Ok(())
    }
}
