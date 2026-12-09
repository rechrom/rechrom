//! Live layer/HUD/resource reads for canonical DebugRectHistory. The history
//! reads the concrete crate::runtime::debug::DebugContext; the HUD subtype is
//! the concrete HeadsUpDisplayLayerImpl.
pub use compositor_layers::cc::layers::layer_impl::layer_tree_impl::{
    HeadsUpDisplayLayerImpl, WebVitalMetricType, WebVitalsDebugRect,
};
