//! Call-scoped main-side access of the commit TreeSynchronizer. The protected
//! commit lease lends the main LayerTreeHost's layer tree alongside the impl
//! target context; the impl Host never discovers the main owner or retains a
//! reverse reference to it.
//!
//! Source: cc/trees/tree_synchronizer.cc:66-100,155-169 walk the main
//! cc::Layers of ThreadUnsafeCommitState (`for (const auto* layer :
//! unsafe_state)`, LayerListConstIterator, and `unsafe_state.LayerById`)
//! while the main thread is parked in the protected commit sequence. The
//! main layers are reached only through the boundary-6 main-layer tree of
//! `layerize_commit::main_layer_tree`.
use layerize_commit::{
    main_callbacks::SynchronizationTrace,
    main_layer_tree::{CommitMainLayer, CommitMainLayerTree},
};

/// The main LayerTreeHost's layer tree lent to TreeSynchronizer for one
/// FinishCommit; it also carries the commit's trace scope.
pub struct MainSynchronizationContext<'a, 'c> {
    pub main: &'a mut (dyn CommitMainLayerTree + 'c),
}
impl SynchronizationTrace for MainSynchronizationContext<'_, '_> {
    fn TraceScope(&self, name: &str, count: Option<usize>) {
        self.main.TraceScope(name, count)
    }
}
impl MainSynchronizationContext<'_, '_> {
    /// Source: cc/trees/commit_state.h:204 (`unsafe_state.num_layers()`).
    pub fn num_layers(&self) -> usize {
        self.main.num_layers()
    }
    /// `for (const auto* layer : unsafe_state)`: the LayerListConstIterator
    /// walk from the root layer. Each callback gets the live main layer;
    /// it may not escape the callback.
    pub fn ForEachMainLayer(&mut self, mut callback: impl FnMut(&mut dyn CommitMainLayer)) {
        self.main.ForEachLayer(&mut |layer| callback(layer));
    }
    /// The main layer `unsafe_state.LayerById(id)` names
    /// (cc/trees/tree_synchronizer.cc:163-164).
    pub fn WithMainLayer(&mut self, id: i32, mut callback: impl FnMut(&mut dyn CommitMainLayer)) {
        self.main.WithLayerById(id, &mut |layer| callback(layer));
    }
}
