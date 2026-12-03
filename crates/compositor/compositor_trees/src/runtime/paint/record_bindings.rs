//! Impl-side trait bindings of the cc/paint values in `layerize_commit::paint`
//! (HostImpl image facets; the TileManager facets live with their traits in
//! compositor_tile, the PictureLayerImpl worklet facet and
//! the PictureLayer NodeInfo facet). The values are shared by both halves; the
//! traits are compositor-local, so their impls live here.
use super::{CpuDrawImage, CpuPaintImage, WorkletPropertyKey, WorkletPropertyValue};
use crate::adapter::{
    geometry::Rect,
    layer_tree_host_impl::ContentColorUsage,
};

impl crate::adapter::layer_tree_host_impl::HostPaintImage for CpuPaintImage {
    fn stable_id(&self) -> crate::adapter::image_animation::PaintImageId {
        self.0.stable_id()
    }
    fn ShouldAnimate(&self) -> bool {
        self.0.ShouldAnimate()
    }
}
impl crate::adapter::layer_tree_host_impl::HostDecodePaintImage for CpuPaintImage {
    fn GetContentColorUsage(&self) -> ContentColorUsage {
        self.0.ContentColorUsage()
    }
}
impl crate::adapter::layer_tree_host_impl::HostDrawImage for CpuDrawImage {
    type PaintImage = CpuPaintImage;
    fn paint_image(&self) -> &CpuPaintImage {
        &self.image
    }
}
