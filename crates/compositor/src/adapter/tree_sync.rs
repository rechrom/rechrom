//! Live Layer/LayerList ownership services for TreeSynchronizer. ReleaseLayer
//! transfers the existing owner object; CreateLayerImpl stays on the Layer
//! owner. Only stable identities, never copied layer state, cross this boundary.
use super::{
    commit_state::CommitStateTypes,
    layer_tree_impl::{LayerTreeLayer, LayerTreeLayerList, MainPropertyTreesFor},
};
use crate::cc::trees::{
    commit_state::{CommitState, ThreadUnsafeCommitState},
    layer_tree_impl::LayerTreeImpl,
};
/// The main side of the commit TreeSynchronizer pulls from is the one
/// concrete main family: its cc::Layers are `layerize`'s concrete Layer
/// classes, lent through the concrete `LayerContext`.
pub use layerize_commit::MainFamily as SyncMain;
/// The main-side context of a main-layer call.
pub type MainLayerContext<'a> = layerize_commit::layers::layer::LayerContext<'a>;
/// The impl family's main side is fixed to `MainFamily`, and its LayerImpl
/// implements every push-target facet the concrete main Layers call.
pub trait SyncTypes:
    super::layer_impl::LayerImplTypes
    + super::layer_tree_impl::LayerTreeTypes<
        Main = layerize_commit::MainFamily,
        Layer: layerize_commit::layers::layer::MainLayerPushTarget,
    >
{
    type MainLayer: SyncMainLayer<Self>;
    /// Lends the pending tree to main layers as the LayerImplFactory of
    /// Layer::CreateLayerImpl (cc/trees/tree_synchronizer.cc PushLayerList).
    fn WithLayerImplFactory<Output>(
        tree: &mut LayerTreeImpl<Self>,
        context: &mut crate::cc::trees::layer_tree_impl::LayerTreeContext<'_, Self>,
        callback: impl FnOnce(
            &mut dyn layerize_commit::layer_impl_factory::LayerImplFactory<
                <Self as super::layer_tree_impl::LayerTreeTypes>::Layer,
            >,
        ) -> Output,
    ) -> Output;
}
/// The impl-tree borrow the push target writes through.
pub type PushImplContext<'a, B> = <<B as super::layer_tree_impl::LayerTreeTypes>::Layer as layerize_commit::push_properties::MainLayerImpl<SyncMain>>::ImplContext<'a>;
pub trait SyncMainLayer<B: SyncTypes> {
    fn id(&self, c: &MainLayerContext<'_>) -> i32;
    fn transform_tree_index_is_valid(
        &self,
        trees: &layerize_commit::PropertyTreesFor<layerize_commit::MainFamily>,
        c: &MainLayerContext<'_>,
    ) -> bool;
    fn effect_tree_index_is_valid(
        &self,
        trees: &layerize_commit::PropertyTreesFor<layerize_commit::MainFamily>,
        c: &MainLayerContext<'_>,
    ) -> bool;
    fn clip_tree_index_is_valid(
        &self,
        trees: &layerize_commit::PropertyTreesFor<layerize_commit::MainFamily>,
        c: &MainLayerContext<'_>,
    ) -> bool;
    fn scroll_tree_index_is_valid(
        &self,
        trees: &layerize_commit::PropertyTreesFor<layerize_commit::MainFamily>,
        c: &MainLayerContext<'_>,
    ) -> bool;
    fn CreateLayerImpl(
        &self,
        tree: &mut LayerTreeImpl<B>,
        tree_context: &mut crate::cc::trees::layer_tree_impl::LayerTreeContext<'_, B>,
        c: &mut MainLayerContext<'_>,
    ) -> Box<B::Layer>;
    fn PushPropertiesTo(
        &self,
        target: &mut B::Layer,
        commit: &mut CommitState<SyncMain>,
        c: &mut MainLayerContext<'_>,
        impl_context: &mut PushImplContext<'_, B>,
    );
}
pub trait SyncImplLayer<B: SyncTypes>: LayerTreeLayer<B> {
    fn scroll_tree_index(&self) -> i32;
    fn CreateLayerImpl(
        &self,
        tree: &mut LayerTreeImpl<B>,
        c: &mut crate::cc::trees::layer_tree_impl::LayerTreeContext<'_, B>,
    ) -> Box<B::Layer>;
    fn MovePropertiesToActiveLayer(
        &mut self,
        target: &mut B::Layer,
        source: &B::LayerSourceContext<'_>,
        target_context: &mut B::LayerContext<'_>,
    );
}
pub trait SyncPictureLayer {
    fn id(&self) -> i32;
}
pub trait SyncLayerList<B: SyncTypes>: LayerTreeLayerList<B> {
    fn ReleaseLayer(&mut self, id: i32) -> Option<Box<B::Layer>>;
}
pub use layerize_commit::main_callbacks::SynchronizationTrace;
pub trait SynchronizationContext<B: SyncTypes>: SynchronizationTrace {
    /// Scoped native LayerListConstIterator walk. Each callback gets the actual
    /// owner and current main context; neither reference may escape the call.
    fn ForEachMainLayer(
        &mut self,
        state: &ThreadUnsafeCommitState<SyncMain>,
        callback: impl FnMut(&B::MainLayer, &mut MainLayerContext<'_>),
    );
    fn WithMainLayer<Output>(
        &mut self,
        identity: <SyncMain as CommitStateTypes>::MainLayerRef,
        callback: impl FnOnce(&B::MainLayer, &mut MainLayerContext<'_>) -> Output,
    ) -> Output;
}
