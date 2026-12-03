//! The main LayerTreeHost's side of the boundary-6 main-layer tree
//! (`layerize_commit::main_layer_tree`): what TreeSynchronizer reads from the
//! main layers during LayerTreeHostImpl::FinishCommit while the main thread
//! is parked in the protected sequence.
//!
//! Source: cc/trees/tree_synchronizer.cc:66-100 (`for (const auto* layer :
//! unsafe_state)`, Layer::CreateLayerImpl), 155-169
//! (`unsafe_state.LayerById(id)`, Layer::PushPropertiesTo);
//! cc/trees/commit_state.h:192-214 (ThreadUnsafeCommitState).
use super::{
    main_host::{LayerTreeHost, MainThreadUnsafeCommitState},
    paint_services::MainLayerServices,
};
use crate::cc::layers::{
    layer::{LayerBorrow, LayerContext, LayerObject},
    layer_list_iterator::LayerListConstIterator,
};
use layerize_commit::{
    commit_state::{CommitState, ThreadUnsafeCommitState},
    layer_impl_factory::LayerImplFactory,
    main_callbacks::SynchronizationTrace,
    main_layer_tree::{
        CommitLayerList, CommitMainHost, CommitMainLayer, CommitMainLayerTree,
        DynMainLayerPushTarget, ErasedPushTarget,
    },
    MainPropertyTrees,
};
use std::{cell::RefCell, ptr::NonNull, sync::Arc};

/// The main LayerTreeHost lent to ProtectedCommitLease
/// (`&unsafe_state` posted with NotifyReadyToCommitOnImpl,
/// cc/trees/proxy_main.cc:474-477,555-560), with the main layer services
/// the read-only LayerContext needs.
///
/// Soundness: `host` targets the main host allocation owned by
/// `LayerizeEngine`; see ProtectedCommitLease. The impl side dereferences it
/// only inside the protected sequence, while every owner-side access waits.
pub struct MainCommitHost {
    host: NonNull<LayerTreeHost>,
    paint: Arc<MainLayerServices>,
}
impl MainCommitHost {
    pub fn new(host: NonNull<LayerTreeHost>, paint: Arc<MainLayerServices>) -> Self {
        Self { host, paint }
    }
}
impl CommitMainHost for MainCommitHost {
    fn WithCommitContext(
        &mut self,
        callback: &mut dyn FnMut(&ThreadUnsafeCommitState, &mut dyn CommitMainLayerTree),
    ) {
        // SAFETY: see the type comment; the lease asserted the open protected
        // sequence before calling.
        let host = unsafe { &mut *self.host.as_ptr() };
        host.WithCommitContext(self.paint.as_ref(), |state, c, _host| {
            // The impl half names ThreadUnsafeCommitState with its `dyn`
            // layer list (commit_state.h:211-213 through CommitLayerList).
            let unsafe_state: &ThreadUnsafeCommitState = state;
            let mut tree = MainCommitLayerTree { state, c };
            callback(unsafe_state, &mut tree);
        });
    }
}

/// ThreadUnsafeCommitState's main layer list with the read-only main
/// LayerContext lent for one FinishCommit.
struct MainCommitLayerTree<'a, 'c> {
    state: &'a MainThreadUnsafeCommitState,
    c: &'a mut LayerContext<'c>,
}
impl SynchronizationTrace for MainCommitLayerTree<'_, '_> {
    fn TraceScope(&self, name: &str, count: Option<usize>) {
        self.c.Services().TraceScope(name, count)
    }
}
impl CommitMainLayerTree for MainCommitLayerTree<'_, '_> {
    // Source: cc/trees/commit_state.h:204.
    fn num_layers(&self) -> usize {
        self.state.layers.num_layers()
    }
    // Source: cc/trees/commit_state.h:199-203 (begin/end over
    // LayerListConstIterator from root_layer).
    fn ForEachLayer(&mut self, callback: &mut dyn FnMut(&mut dyn CommitMainLayer)) {
        let mut iterator = LayerListConstIterator::new(
            self.state.layers.root_layer.as_ref().map(|layer| layer.borrow()),
            &*self.c,
        );
        while let Some(layer) = iterator.Dereference() {
            WithMainLayer(layer, self.c, callback);
            iterator.Increment(&*self.c);
        }
    }
    // Source: cc/trees/commit_state.h:205-208; cc/trees/tree_synchronizer.cc:163-164.
    fn WithLayerById(&mut self, id: i32, callback: &mut dyn FnMut(&mut dyn CommitMainLayer)) {
        let layer = self.state.layers.LayerById(id).expect("main layer");
        WithMainLayer(&layer, self.c, callback);
    }
}

fn WithMainLayer(
    layer: &LayerBorrow,
    c: &mut LayerContext<'_>,
    callback: &mut dyn FnMut(&mut dyn CommitMainLayer),
) {
    layer.WithSource(c, |layer, c| callback(&mut MainCommitLayer { layer, c }));
}

/// One live main Layer (its most-derived object) with the main context.
struct MainCommitLayer<'a, 'c> {
    layer: &'a dyn LayerObject,
    c: &'a mut LayerContext<'c>,
}
impl CommitMainLayer for MainCommitLayer<'_, '_> {
    fn id(&self) -> i32 {
        self.layer.base().id()
    }
    // Source: cc/layers/layer.cc:1300-1305.
    fn transform_tree_index_is_valid(&self, trees: &MainPropertyTrees) -> bool {
        self.layer.base().transform_tree_index_is_valid(trees, &*self.c)
    }
    // Source: cc/layers/layer.cc:1329-1334.
    fn clip_tree_index_is_valid(&self, trees: &MainPropertyTrees) -> bool {
        self.layer.base().clip_tree_index_is_valid(trees, &*self.c)
    }
    // Source: cc/layers/layer.cc:1358-1363.
    fn effect_tree_index_is_valid(&self, trees: &MainPropertyTrees) -> bool {
        self.layer.base().effect_tree_index_is_valid(trees, &*self.c)
    }
    // Source: cc/layers/layer.cc:1387-1392.
    fn scroll_tree_index_is_valid(&self, trees: &MainPropertyTrees) -> bool {
        self.layer.base().scroll_tree_index_is_valid(trees, &*self.c)
    }
    // Source: cc/layers/layer.h:751-752 and the derived overrides.
    fn CreateLayerImpl(&mut self, tree: &mut dyn LayerImplFactory<()>) {
        let _ = self.layer.CreateLayerImpl(tree, self.c);
    }
    // Source: cc/layers/layer.cc:1583-1594.
    fn PushPropertiesTo(
        &mut self,
        target: &mut dyn DynMainLayerPushTarget,
        commit: &mut CommitState,
    ) {
        let cell = RefCell::new(target);
        let (mut target, mut impl_tree) = ErasedPushTarget::new(&cell);
        self.layer.PushPropertiesTo(&mut target, commit, self.c, &mut impl_tree);
    }
}
