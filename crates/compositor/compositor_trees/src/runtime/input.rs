//! The cc/metrics values InputHandler names live with it in
//! `compositor_input::metrics`; this path keeps LayerTreeHostImpl's facets
//! over them.
use crate::cc::trees::layer_tree_host_impl::services::HostScrollLatency;
use crate::cc::trees::layer_tree_host_impl::services::HostScrollLatencyComponent;
use compositor_scheduler::TimeTicks;

pub use compositor_input::metrics::*;

impl HostScrollLatency for LatencyInfo {
    fn FindLatency(
        &self,
        component: HostScrollLatencyComponent,
        timestamp: &mut TimeTicks,
    ) -> bool {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .FindLatency(component, timestamp)
    }
}
