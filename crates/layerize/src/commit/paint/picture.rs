//! Immutable recording/raster metadata products. Playback and pixel allocation
//! remain injected raster capabilities; this module owns no renderer or cache.
//! RecordingSource (main) creates the RasterSource that the impl tiling reads,
//! so these values are commit vocabulary; impl-only facets of them are
//! implemented in the compositor (runtime/paint/picture.rs).
use super::{ContentDisplayItemList, CpuPaintOpBuffer, CpuPaintRecord, NodeInfo};
use crate::{
    adapter::{geometry::Rect, layer_tree_impl::Color4f},
    commit::skia_value_backend::PaintSkiaBackend,
};
use std::sync::Arc;
pub struct Picture<R: PaintSkiaBackend> {
    pub record: CpuPaintRecord<R>,
    pub bounds: Rect,
}
// cc::RasterSource is a cc/raster value (cc_raster), read by the impl tilings
// and the raster service.
pub use cc_raster::raster_source::{RasterDebugName, RasterSourceStorage};

/// Actual external SkPicture recorder. The wrapper owns its recording target,
/// and only borrows a buffer for the duration of playback.
pub trait CpuPictureRecorderValue<R: PaintSkiaBackend>: super::CpuPaintCanvas<R> {
    fn BeginRecording(&mut self, width: i32, height: i32);
    fn Clear(&mut self, color: Color4f);
    fn DrawColor(&mut self, color: Color4f);
    fn FinishRecordingAsPicture(self: Box<Self>) -> Arc<Picture<R>>;
}
pub struct CpuPictureRecorder<R: PaintSkiaBackend>(pub Box<dyn CpuPictureRecorderValue<R>>);
impl<
        R: PaintSkiaBackend,
        B: crate::adapter::solid_color_layer::SolidColorLayerTypes<Picture = Picture<R>>,
    > crate::adapter::solid_color_layer::SolidColorPictureRecorder<B> for CpuPictureRecorder<R>
{
    fn BeginRecording(&mut self, width: i32, height: i32) {
        self.0.BeginRecording(width, height)
    }
    fn DrawColor(&mut self, color: Color4f) {
        self.0.DrawColor(color)
    }
    fn FinishRecordingAsPicture(self) -> Arc<Picture<R>> {
        self.0.FinishRecordingAsPicture()
    }
}
impl<R: PaintSkiaBackend> super::display_item_list_types::DisplayCanvas for CpuPictureRecorder<R> {
    fn LocalClipBounds(&self) -> Option<Rect> {
        self.0.LocalClipBounds()
    }
}
impl<R: PaintSkiaBackend> super::CpuPaintCanvas<R> for CpuPictureRecorder<R> {
    fn Playback(
        &mut self,
        buffer: &CpuPaintOpBuffer<R>,
        params: &mut super::RasterPlaybackParams<'_, R>,
        local: bool,
        offsets: Option<&[usize]>,
    ) {
        self.0.Playback(buffer, params, local, offsets)
    }
}
impl<
        R: PaintSkiaBackend,
        B: crate::adapter::picture_layer::PictureLayerTypes<
            Picture = Picture<R>,
            PictureRecorder = Self,
        >,
    > crate::adapter::picture_layer::PictureRecorder<B> for CpuPictureRecorder<R>
{
    fn BeginRecording(&mut self, width: i32, height: i32) {
        self.0.BeginRecording(width, height)
    }
    fn Clear(&mut self, color: Color4f) {
        self.0.Clear(color)
    }
    fn FinishRecordingAsPicture(self) -> Arc<Picture<R>> {
        self.0.FinishRecordingAsPicture()
    }
}
impl<
        R: PaintSkiaBackend,
        B: crate::adapter::picture_layer::PictureLayerTypes<
            NodeInfo = NodeInfo,
            PictureRecorder = CpuPictureRecorder<R>,
        >,
    > crate::adapter::picture_layer::PictureDisplayItemList<B> for ContentDisplayItemList<R>
{
    type RasterInducingScrolls<'a> = std::iter::Copied<
        std::collections::btree_map::Keys<
            'a,
            crate::adapter::input_types::ElementId,
            super::display_item_list::RasterInducingScrollInfo,
        >,
    >;
    fn content_color_usage(&self) -> crate::adapter::layer_tree_host_impl::ContentColorUsage {
        Self::content_color_usage(self)
    }
    fn raster_inducing_scrolls(&self) -> Self::RasterInducingScrolls<'_> {
        Self::raster_inducing_scrolls(self).keys().copied()
    }
    fn CaptureContent(&self, rect: Rect, content: &mut Vec<NodeInfo>) {
        Self::CaptureContent(self, rect, content)
    }
    fn Raster(
        &self,
        recorder: &mut CpuPictureRecorder<R>,
        scrolls: &crate::adapter::prioritized_tile::ScrollOffsetMap,
    ) {
        Self::Raster(self, recorder, Some(scrolls))
    }
}
