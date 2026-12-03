//! The LayerTreeHostImpl values and facets the LayerImpl classes name. The
//! host itself lives in compositor_trees; its adapter re-exports these.
pub use compositor_draw::surface_id::ContentColorUsage;
pub use layerize_commit::color_space::HostImageDecodingMode;

// Kept: LayerImpl::layer_tree_impl() upward call (the display list the host's
// GPU-rasterization decision reads off a picture layer).
pub trait HostDisplayItemList {
    fn num_slow_paths_up_to_min_for_MSAA(&self) -> i32;
    fn has_non_aa_paint(&self) -> bool;
}
// Kept: LayerImpl::layer_tree_impl() upward call (the picture layer identity
// the host's tile and display reads resolve).
pub trait PictureLayerDisplayRead {
    fn id(&self) -> i32;
}
pub trait HostTraceValue: layerize_commit::property_types::PropertyTrace {
    fn ToFormattedJSON(&self) -> String;
}
