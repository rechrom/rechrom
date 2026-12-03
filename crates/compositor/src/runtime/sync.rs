//! Call-scoped native TreeSynchronizer main-side access. The assembly root
//! lends PAC's actual context alongside the impl target context; cc Host never
//! discovers the main owner or retains a reverse reference to it.
use crate::{
    adapter::{
        main_layer::MainLayerHostId,
        tree_sync::{MainLayerContext, SyncMain, SyncMainLayer, SyncTypes, SynchronizationTrace},
    },
    cc::{
        layers::{
            layer::{LayerBorrow, LayerRef},
            layer_list_iterator::LayerListConstIterator,
        },
        trees::{
            commit_state::{CommitState, ThreadUnsafeCommitState},
            layer_tree_impl::{LayerTreeContext, LayerTreeImpl},
        },
    },
};

impl<B: SyncTypes> SyncMainLayer<B> for LayerBorrow {
    fn id(&self, c: &MainLayerContext<'_>) -> i32 {
        self.WithSourceRef(c, |layer, _| layer.base().id())
    }
    fn transform_tree_index_is_valid(
        &self,
        p: &layerize::commit::PropertyTreesFor<layerize::commit::MainFamily>,
        c: &MainLayerContext<'_>,
    ) -> bool {
        self.WithSourceRef(c, |layer, c| {
            layer.base().transform_tree_index_is_valid(p, c)
        })
    }
    fn effect_tree_index_is_valid(
        &self,
        p: &layerize::commit::PropertyTreesFor<layerize::commit::MainFamily>,
        c: &MainLayerContext<'_>,
    ) -> bool {
        self.WithSourceRef(c, |layer, c| layer.base().effect_tree_index_is_valid(p, c))
    }
    fn clip_tree_index_is_valid(
        &self,
        p: &layerize::commit::PropertyTreesFor<layerize::commit::MainFamily>,
        c: &MainLayerContext<'_>,
    ) -> bool {
        self.WithSourceRef(c, |layer, c| layer.base().clip_tree_index_is_valid(p, c))
    }
    fn scroll_tree_index_is_valid(
        &self,
        p: &layerize::commit::PropertyTreesFor<layerize::commit::MainFamily>,
        c: &MainLayerContext<'_>,
    ) -> bool {
        self.WithSourceRef(c, |layer, c| layer.base().scroll_tree_index_is_valid(p, c))
    }
    fn CreateLayerImpl(
        &self,
        tree: &mut LayerTreeImpl<B>,
        tc: &mut LayerTreeContext<'_, B>,
        c: &mut MainLayerContext<'_>,
    ) -> Box<B::Layer> {
        B::WithLayerImplFactory(tree, tc, |factory| {
            self.WithSource(c, |layer, c| layer.CreateLayerImpl(factory, c))
        })
    }
    fn PushPropertiesTo(
        &self,
        target: &mut B::Layer,
        commit: &mut CommitState<SyncMain>,
        c: &mut MainLayerContext<'_>,
        ic: &mut crate::adapter::tree_sync::PushImplContext<'_, B>,
    ) {
        self.WithSource(c, |layer, c| layer.PushPropertiesTo(target, commit, c, ic));
    }
}

pub struct MainSynchronizationContext<'a, 'c, B: SyncTypes> {
    pub main: &'a mut MainLayerContext<'c>,
    pub host: MainLayerHostId,
    pub trace: &'a dyn SynchronizationTrace,
    pub _family: std::marker::PhantomData<fn() -> B>,
}
impl<B: SyncTypes> SynchronizationTrace for MainSynchronizationContext<'_, '_, B> {
    fn TraceScope(&self, name: &str, count: Option<usize>) {
        self.trace.TraceScope(name, count)
    }
}
impl<B> crate::adapter::tree_sync::SynchronizationContext<B>
    for MainSynchronizationContext<'_, '_, B>
where
    B: SyncTypes<
        MainLayer = LayerBorrow,
        Main: crate::adapter::commit_state::CommitStateTypes<
            MainLayerRef = LayerBorrow,
            MainRootLayer = LayerRef,
        >,
    >,
{
    fn ForEachMainLayer(
        &mut self,
        state: &ThreadUnsafeCommitState<SyncMain>,
        mut callback: impl FnMut(&B::MainLayer, &mut MainLayerContext<'_>),
    ) {
        let mut iterator = LayerListConstIterator::new(
            state.root_layer.as_ref().map(|layer| layer.borrow()),
            self.main,
        );
        while let Some(layer) = iterator.Dereference() {
            callback(layer, self.main);
            iterator.Increment(self.main);
        }
    }
    fn WithMainLayer<Output>(
        &mut self,
        identity: LayerBorrow,
        callback: impl FnOnce(&B::MainLayer, &mut MainLayerContext<'_>) -> Output,
    ) -> Output {
        callback(&identity, self.main)
    }
}

// The root passes its live main context explicitly through LayerTreeImpl's
// commit entry. No Host-to-main lookup/factory or persistent callback exists.
impl<B> crate::adapter::layer_tree_impl::LayerTreeSynchronizer<B>
    for crate::cc::trees::tree_synchronizer::TreeSynchronizer
where
    B: SyncTypes<
        MainLayer = LayerBorrow,
        Main: crate::adapter::commit_state::CommitStateTypes<
            MainLayerRef = LayerBorrow,
            MainRootLayer = LayerRef,
        >,
        CommitState = CommitState<SyncMain>,
        UnsafeCommitState = ThreadUnsafeCommitState<SyncMain>,
    >,
    B::Layer: crate::adapter::tree_sync::SyncImplLayer<B>,
    B::LayerList: crate::adapter::tree_sync::SyncLayerList<B>,
    for<'a> B::Layer: crate::adapter::main_layer::MainLayerImpl<
        SyncMain,
        ImplContext<'a> = crate::adapter::layer_impl::LayerImplContext<'a, B>,
    >,
{
    type MainContext<'a, 'c>
        = MainSynchronizationContext<'a, 'c, B>
    where
        B: 'a + 'c,
        'c: 'a;
    fn SynchronizeTrees(
        commit: &mut CommitState<SyncMain>,
        unsafe_state: &ThreadUnsafeCommitState<SyncMain>,
        tree: &mut LayerTreeImpl<B>,
        context: &mut LayerTreeContext<'_, B>,
        main: &mut Self::MainContext<'_, '_>,
    ) {
        Self::SynchronizeTreesFromMain(commit, unsafe_state, tree, context, main);
    }
    fn PushLayerProperties(
        commit: &mut CommitState<SyncMain>,
        unsafe_state: &ThreadUnsafeCommitState<SyncMain>,
        tree: &mut LayerTreeImpl<B>,
        context: &mut LayerTreeContext<'_, B>,
        main: &mut Self::MainContext<'_, '_>,
        _discardable_image_updates: &mut Vec<i32>,
    ) {
        // Source cc155-169 pushes dirty fields. The caller's unique updater is used
        // by the following canonical CommitPendingRasterSource phase, not this walk.
        Self::PushLayerPropertiesFromMain(commit, unsafe_state, tree, context, main);
    }
}
