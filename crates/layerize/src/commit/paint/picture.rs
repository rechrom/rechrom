//! Immutable recording/raster metadata products. Playback and pixel allocation
//! remain injected raster capabilities; this module owns no renderer or cache.
//! RecordingSource (main) creates the RasterSource that the impl tiling reads,
//! so these values are commit vocabulary; impl-only facets of them are
//! implemented in the compositor (runtime/paint/picture.rs).
use super::{
    display_item_list_types::DirectlyCompositedImageInfo, ContentDisplayItemList, CpuPaintRecord,
    NodeInfo,
};
use crate::{
    adapter::recording_source::{RecordingDisplayItemList, RecordingSourceTypes},
    cc::layers::recording_source::RecordingSource,
    commit::{
        geometry::Rect, input_types::ElementId, skia_region::SkRegion, ContentColorUsage,
        ScrollOffsetMap,
    },
    runtime::paint::CpuPictureRecorder,
};
use compositor_values::color4f::Color4f;
use std::sync::{Arc, RwLock};

/// The finished SkPicture of a PictureLayer / SolidColorLayer recording.
pub struct Picture {
    pub record: CpuPaintRecord<SkRegion>,
    pub bounds: Rect,
}
pub struct CpuRecordingTypes;
impl RecordingSourceTypes for CpuRecordingTypes {
    type RegionBackend = SkRegion;
    type DirectlyCompositedImageInfo = DirectlyCompositedImageInfo;
    type DisplayItemList = ContentDisplayItemList<SkRegion>;
    type RasterSource = RasterSourceStorage<SkRegion>;
}
impl RecordingDisplayItemList<DirectlyCompositedImageInfo> for ContentDisplayItemList<SkRegion> {
    fn bounds(&self) -> Option<Rect> {
        Self::bounds(self)
    }
    fn NeedsAdditionalInvalidationForLCDText(&self, old: &Self) -> bool {
        Self::NeedsAdditionalInvalidationForLCDText(self, old)
    }
    fn EmitTraceSnapshot(&self) {
        Self::EmitTraceSnapshot(self)
    }
    fn GetDirectlyCompositedImageInfo(&self) -> Option<DirectlyCompositedImageInfo> {
        Self::GetDirectlyCompositedImageInfo(self)
    }
    fn TotalOpCount(&self) -> usize {
        Self::TotalOpCount(self)
    }
    fn GetColorIfSolidInRect(&self, rect: Rect, color: &mut Color4f, max_ops: usize) -> bool {
        Self::GetColorIfSolidInRect(self, rect, color, max_ops as i32)
    }
}
// cc::RasterSource is a cc/raster value (cc_raster), read by the impl tilings
// and the raster service.
pub use cc_raster::raster_source::{RasterDebugName, RasterSourceStorage};

/// RecordingSource::CreateRasterSource (cc/layers/recording_source.cc) with
/// the RasterSource(const RecordingSource*) constructor
/// (cc/raster/raster_source.cc:26-40): the immutable metadata values the
/// recording owns; the display-list lease stays shared.
pub fn CreateRasterSource(recording: &RecordingSource) -> RasterSourceStorage<SkRegion> {
    let value = recording.RasterSourceFields();
    if { static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *ENV_SWITCH.get_or_init(|| std::env::var_os("RECHROM_TRACE_PARTIAL_RASTER").is_some()) } {
        eprintln!(
            "partial-full-replay-source count={} requires_clear={}",
            value.full_replays_for_partial_raster.len(),
            value.requires_clear
        );
    }
    let source = RasterSourceStorage {
        display_list: value.display_list.clone(),
        background_color: *value.background_color,
        requires_clear: *value.requires_clear,
        is_solid_color: *value.is_solid_color,
        solid_color: *value.solid_color,
        recorded_bounds: *value.recorded_bounds,
        size: *value.size,
        slow_down_raster_scale_factor_for_debug: *value.slow_down_raster_scale_factor_for_debug,
        recording_scale_factor: *value.recording_scale_factor,
        directly_composited_image_info: value.directly_composited_image_info.clone(),
        full_replays_for_partial_raster: value.full_replays_for_partial_raster.to_vec(),
        debug_name: RwLock::new(String::new()),
    };
    debug_assert!(
        source.recorded_bounds.IsEmpty()
            || Rect::new(0, 0, source.size.width(), source.size.height())
                .Contains(source.recorded_bounds)
    );
    source
}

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
            Recording = CpuRecordingTypes,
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
