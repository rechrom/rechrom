//! Immutable recording/raster metadata products. Playback and pixel allocation
//! remain injected raster capabilities; this module owns no renderer or cache.
//! RecordingSource (main) creates the RasterSource that the impl tiling reads,
//! so these values are commit vocabulary; impl-only facets of them are
//! implemented in the compositor (runtime/paint/picture.rs).
use super::{ContentDisplayItemList, CpuPaintRecord, NodeInfo};
use crate::{
    commit::{
        geometry::Rect, input_types::ElementId, skia_region::SkRegion, ContentColorUsage,
        ScrollOffsetMap,
    },
    runtime::paint::CpuPictureRecorder,
};
use compositor_values::color4f::Color4f;
use std::sync::Arc;

/// The finished SkPicture of a PictureLayer / SolidColorLayer recording.
pub struct Picture {
    pub record: CpuPaintRecord<SkRegion>,
    pub bounds: Rect,
}
// cc::RasterSource is a cc/raster value (cc_raster), read by the impl tilings
// and the raster service.
pub use cc_raster::raster_source::{RasterDebugName, RasterSourceStorage};

// The SkPictureRecorder (`CpuPictureRecorder`, runtime/paint/services.rs) as
// the main layers record through it.
impl<B: crate::adapter::solid_color_layer::SolidColorLayerTypes<Picture = Picture>>
    crate::adapter::solid_color_layer::SolidColorPictureRecorder<B> for CpuPictureRecorder
{
    fn BeginRecording(&mut self, width: i32, height: i32) {
        CpuPictureRecorder::BeginRecording(self, width, height)
    }
    fn DrawColor(&mut self, color: Color4f) {
        CpuPictureRecorder::DrawColor(self, color)
    }
    fn FinishRecordingAsPicture(self) -> Arc<Picture> {
        CpuPictureRecorder::FinishRecordingAsPicture(self)
    }
}
impl<
        B: crate::adapter::picture_layer::PictureLayerTypes<
            Picture = Picture,
            PictureRecorder = Self,
        >,
    > crate::adapter::picture_layer::PictureRecorder<B> for CpuPictureRecorder
{
    fn BeginRecording(&mut self, width: i32, height: i32) {
        CpuPictureRecorder::BeginRecording(self, width, height)
    }
    fn Clear(&mut self, color: Color4f) {
        CpuPictureRecorder::Clear(self, color)
    }
    fn FinishRecordingAsPicture(self) -> Arc<Picture> {
        CpuPictureRecorder::FinishRecordingAsPicture(self)
    }
}
impl<
        B: crate::adapter::picture_layer::PictureLayerTypes<
            NodeInfo = NodeInfo,
            PictureRecorder = CpuPictureRecorder,
        >,
    > crate::adapter::picture_layer::PictureDisplayItemList<B> for ContentDisplayItemList<SkRegion>
{
    type RasterInducingScrolls<'a> = std::iter::Copied<
        std::collections::btree_map::Keys<
            'a,
            ElementId,
            super::display_item_list::RasterInducingScrollInfo,
        >,
    >;
    fn content_color_usage(&self) -> ContentColorUsage {
        Self::content_color_usage(self)
    }
    fn raster_inducing_scrolls(&self) -> Self::RasterInducingScrolls<'_> {
        Self::raster_inducing_scrolls(self).keys().copied()
    }
    fn CaptureContent(&self, rect: Rect, content: &mut Vec<NodeInfo>) {
        Self::CaptureContent(self, rect, content)
    }
    fn Raster(&self, recorder: &mut CpuPictureRecorder, scrolls: &ScrollOffsetMap) {
        Self::Raster(self, recorder, Some(scrolls))
    }
}
