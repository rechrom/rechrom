//! Impl-side trait bindings of the cc/paint values in `layerize_commit::paint`
//! (HostImpl image facets; the TileManager facets live with their traits in
//! compositor_tile, the PictureLayerImpl worklet facet and
//! the PictureLayer NodeInfo facet). The values are shared by both halves; the
//! traits are compositor-local, so their impls live here.
use super::{CpuDrawImage, CpuPaintImage, WorkletPropertyKey, WorkletPropertyValue};
use layerize_commit::geometry::Rect;
use crate::cc::trees::layer_tree_host_impl::services::ContentColorUsage;

impl crate::cc::trees::layer_tree_host_impl::services::HostPaintImage for CpuPaintImage {
    fn stable_id(&self) -> compositor_layers::cc::trees::image_animation_controller::image_animation::PaintImageId {
        self.0.stable_id()
    }
    fn ShouldAnimate(&self) -> bool {
        self.0.ShouldAnimate()
    }
}
impl crate::cc::trees::layer_tree_host_impl::services::HostDecodePaintImage for CpuPaintImage {
    fn GetContentColorUsage(&self) -> ContentColorUsage {
        self.0.ContentColorUsage()
    }
}
impl crate::cc::trees::layer_tree_host_impl::services::HostDrawImage for CpuDrawImage {
    type PaintImage = CpuPaintImage;
    fn paint_image(&self) -> &CpuPaintImage {
        &self.image
    }
}
