//! Call-scoped main-side access of the commit TreeSynchronizer. The assembly
//! root lends the main LayerTreeHost's LayerContext alongside the impl target
//! context; the impl Host never discovers the main owner or retains a reverse
//! reference to it.
//!
//! Source: cc/trees/tree_synchronizer.cc:66-100,155-169 walk the main
//! cc::Layers of ThreadUnsafeCommitState (`for (const auto* layer :
//! unsafe_state)`, LayerListConstIterator, and `unsafe_state.layer_id_map`)
//! while the main thread is parked in the protected commit sequence.
use crate::cc::{
    layers::{layer::LayerBorrow, layer_list_iterator::LayerListConstIterator},
    trees::commit_state::ThreadUnsafeCommitState,
};
use layerize_commit::{
    cc::layers::layer::{LayerContext as MainLayerContext, MainLayerHostId},
    main_callbacks::SynchronizationTrace,
};

/// The main LayerTreeHost's LayerContext lent to TreeSynchronizer for one
/// FinishCommit, with the main host identity and the commit's trace scope.
pub struct MainSynchronizationContext<'a, 'c> {
    pub main: &'a mut MainLayerContext<'c>,
    pub host: MainLayerHostId,
    pub trace: &'a dyn SynchronizationTrace,
}
impl SynchronizationTrace for MainSynchronizationContext<'_, '_> {
    fn TraceScope(&self, name: &str, count: Option<usize>) {
        self.trace.TraceScope(name, count)
    }
}
impl MainSynchronizationContext<'_, '_> {
    /// `for (const auto* layer : unsafe_state)`: the scoped native
    /// LayerListConstIterator walk from the root layer. Each callback gets the
    /// live main layer and the current main context; neither may escape it.
    pub fn ForEachMainLayer(
        &mut self,
        state: &ThreadUnsafeCommitState,
        mut callback: impl FnMut(&LayerBorrow, &mut MainLayerContext<'_>),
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
    /// The main layer `unsafe_state.LayerById(id)` names, with the current
    /// main context (cc/trees/tree_synchronizer.cc:162-166).
    pub fn WithMainLayer<Output>(
        &mut self,
        layer: &LayerBorrow,
        callback: impl FnOnce(&LayerBorrow, &mut MainLayerContext<'_>) -> Output,
    ) -> Output {
        callback(layer, self.main)
    }
}
