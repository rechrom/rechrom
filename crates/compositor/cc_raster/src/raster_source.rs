//! cc::RasterSource (cc/raster/raster_source.h). RecordingSource (main)
//! creates it (RecordingSource::CreateRasterSource, in layerize) and the impl
//! tilings and the raster service read it. The PictureLayerImpl reads are
//! inherent here; the TileManager facets are implemented by the compositor,
//! which owns those traits.
use cc_paint::display_item_list_types::DirectlyCompositedImageInfo;
use cc_paint::ContentDisplayItemList;
use compositor_tree::geometry::{Rect, Size};
use compositor_values::color4f::Color4f;
use std::{
    ops::Deref,
    sync::{Arc, RwLock, RwLockReadGuard},
};

/// One recorded full-replay region for partial raster
/// (cc/raster/raster_source.h, RecordingSource invalidation bookkeeping).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartialRasterFullReplay {
    pub outer: Rect,
    pub inner: Rect,
    pub replay_rect: Rect,
}

/// Source: cc/raster/raster_source.cc:26-40. These are precisely the immutable
/// metadata values owned by RasterSource; its recording lease remains shared.
pub struct RasterSourceStorage {
    pub display_list: Option<Arc<ContentDisplayItemList>>,
    pub background_color: Color4f,
    pub requires_clear: bool,
    pub is_solid_color: bool,
    pub solid_color: Color4f,
    pub recorded_bounds: Rect,
    pub size: Size,
    pub slow_down_raster_scale_factor_for_debug: i32,
    pub recording_scale_factor: f32,
    pub directly_composited_image_info: Option<DirectlyCompositedImageInfo>,
    pub full_replays_for_partial_raster: Vec<PartialRasterFullReplay>,
    pub debug_name: RwLock<String>,
}
impl RasterSourceStorage {
    pub fn display_list(&self) -> &Option<Arc<ContentDisplayItemList>> {
        &self.display_list
    }
    // Source: cc/raster/raster_source.h GetDisplayItemList.
    pub fn GetDisplayItemList(&self) -> &Option<Arc<ContentDisplayItemList>> {
        &self.display_list
    }
    // Source: cc/raster/raster_source.cc:166-168.
    pub fn HasRecordings(&self) -> bool {
        self.display_list.is_some() && !self.recorded_bounds.IsEmpty()
    }
    // Source: cc/raster/raster_source.h GetSolidColor.
    pub fn GetSolidColor(&self) -> Color4f {
        debug_assert!(self.is_solid_color);
        self.solid_color
    }
    // Source: cc/raster/raster_source.h directly_composited_image_info.
    pub fn directly_composited_image_info(&self) -> Option<&DirectlyCompositedImageInfo> {
        self.directly_composited_image_info.as_ref()
    }
    // Source: cc/raster/raster_source.cc DidBeginTracing.
    pub fn DidBeginTracing(&self) {
        if let Some(list) = &self.display_list {
            list.EmitTraceSnapshot();
        }
    }
    // Source: cc/raster/raster_source.h set_debug_name.
    pub fn set_debug_name(&self, name: &str) {
        *self
            .debug_name
            .write()
            .expect("native source debug name poisoned") = name.to_owned();
    }
    // Source: cc/raster/raster_source.cc AsValueInto.
    pub fn AsValueInto(&self, value: &mut impl compositor_tree::property_types::PropertyTrace) {
        if let Some(list) = &self.display_list {
            value.BeginDictionaryUnnamed();
            value.SetString("id_ref", &format!("0x{:x}", Arc::as_ptr(list) as usize));
            value.EndDictionary();
        }
    }
    pub fn FullReplaysForPartialRaster(&self) -> &[PartialRasterFullReplay] {
        &self.full_replays_for_partial_raster
    }
    pub fn DebugName(&self) -> RasterDebugName<'_> {
        RasterDebugName(
            self.debug_name
                .read()
                .expect("native source debug name poisoned"),
        )
    }
}
pub struct RasterDebugName<'a>(RwLockReadGuard<'a, String>);
impl Deref for RasterDebugName<'_> {
    type Target = str;
    fn deref(&self) -> &str {
        self.0.as_str()
    }
}
// Source: cc/raster/raster_source.h (the reads tilings and TileManager make).
impl RasterSourceStorage {
    pub fn IsSolidColor(&self) -> bool {
        self.is_solid_color
    }
    pub fn size(&self) -> Size {
        self.size
    }
    // Source: cc/raster/raster_source.h:118-122. Direct image rasterization uses
    // full size; the stored recorded rectangle itself is never rewritten.
    pub fn recorded_bounds(&self) -> Rect {
        if self.directly_composited_image_info.is_some() {
            Rect::FromXYWH(0, 0, self.size.width(), self.size.height())
        } else {
            self.recorded_bounds
        }
    }
    pub fn IntersectsRect(&self, rect: Rect) -> bool {
        self.recorded_bounds().Intersects(rect)
    }
    pub fn debug_name(&self) -> RasterDebugName<'_> {
        self.DebugName()
    }
    pub fn content_color_usage(&self) -> compositor_values::surface_id::ContentColorUsage {
        self.display_list
            .as_ref()
            .expect("source CHECK(display_list_)")
            .content_color_usage()
    }
    // Source: cc/raster/raster_source.cc:137-145.
    pub fn PerformSolidColorAnalysis(&self, rect: &Rect, color: &mut Color4f, max_ops: i32) -> bool {
        let mut rect = *rect;
        rect.Intersect(Rect::FromXYWH(0, 0, self.size.width(), self.size.height()));
        rect = compositor_tree::geometry::ScaleToRoundedRect(rect, self.recording_scale_factor);
        self.display_list
            .as_ref()
            .expect("source CHECK(display_list_)")
            .GetColorIfSolidInRect(rect, color, max_ops)
    }
}
