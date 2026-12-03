//! Impl-side facets of the cc recording values (PictureRasterSource,
//! TileManagerRasterSource, discardable-image facets) and gfx AxisTransform2d.
//! The values live in layerize_commit::paint; the micro-benchmark and the
//! main Layer service bundle in layerize::runtime::paint.
use crate::runtime::skia::SkRegion;
use super::{ContentDisplayItemList, RasterDebugName, RasterSourceStorage};
use crate::{
    adapter::{
        geometry::Rect, layer_tree_impl::Color4f,
        picture_layer_impl::{DirectlyCompositedImageInfo, PictureRasterSource},
        property_types::PropertyTrace,
    },
    runtime::types::CpuSkiaBackend,
};
use std::sync::Arc;
impl
    crate::adapter::tile_manager::TileManagerRasterSource<
        crate::runtime::types::CpuCompositorTypes<SkRegion>,
    > for RasterSourceStorage<SkRegion>
{
    type DisplayItemList = ContentDisplayItemList<SkRegion>;
    type DebugName<'a>
        = RasterDebugName<'a>
    where
        Self: 'a;
    fn debug_name(&self) -> Self::DebugName<'_> {
        self.DebugName()
    }
    fn content_color_usage(&self) -> crate::adapter::layer_tree_host_impl::ContentColorUsage {
        self.display_list
            .as_ref()
            .expect("source CHECK(display_list_)")
            .content_color_usage()
    }
    fn GetDisplayItemList(&self) -> &Self::DisplayItemList {
        self.display_list
            .as_deref()
            .expect("source CHECK(display_list_)")
    }
    // Source: cc/raster/raster_source.cc:137-145.
    fn PerformSolidColorAnalysis(&self, rect: &Rect, color: &mut Color4f, max_ops: i32) -> bool {
        let mut rect = *rect;
        rect.Intersect(Rect::new(0, 0, self.size.width(), self.size.height()));
        rect = crate::adapter::geometry::ScaleToRoundedRect(rect, self.recording_scale_factor);
        self.display_list
            .as_ref()
            .expect("source CHECK(display_list_)")
            .GetColorIfSolidInRect(rect, color, max_ops)
    }
}
// gfx::AxisTransform2d is a cc/gfx shared value.
pub use compositor_values::axis_transform2d::RasterTransform;
