//! Host-owned external value/capability bindings. The trace value the layers
//! write into lives in compositor_layers; the host's tile-state facet stays here.
pub use compositor_layers::runtime::host::*;

// Native GlobalState remains the single resident value owned by HostImpl.
impl crate::cc::trees::layer_tree_host_impl::services::HostImplGlobalTileState
    for crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority
{
    fn set_tree_priority(&mut self, value: crate::cc::tiles::tile_priority::TreePriority) {
        self.tree_priority = value
    }
    fn set_viewport_size(&mut self, value: layerize_commit::geometry::Size) {
        self.viewport_size = value
    }
    fn hard_memory_limit_in_bytes(&self) -> usize {
        self.hard_memory_limit_in_bytes
    }
    fn soft_memory_limit_in_bytes(&self) -> usize {
        self.soft_memory_limit_in_bytes
    }
    fn num_resources_limit(&self) -> usize {
        self.num_resources_limit
    }
    fn set_hard_memory_limit_in_bytes(&mut self, value: usize) {
        self.hard_memory_limit_in_bytes = value
    }
    fn set_soft_memory_limit_in_bytes(&mut self, value: usize) {
        self.soft_memory_limit_in_bytes = value
    }
    fn set_num_resources_limit(&mut self, value: usize) {
        self.num_resources_limit = value
    }
    fn set_memory_limit_policy(
        &mut self,
        value: compositor_resource::resource_types::TileMemoryLimitPolicy,
    ) {
        self.memory_limit_policy = value
    }
}
