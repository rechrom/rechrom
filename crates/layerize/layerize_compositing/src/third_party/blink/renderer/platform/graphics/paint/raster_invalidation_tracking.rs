// Copyright 2016 The Chromium Authors. BSD-style license in LICENSE.
// Source: third_party/blink/renderer/platform/graphics/paint/raster_invalidation_tracking.h:1-120.
// Source: third_party/blink/renderer/platform/graphics/paint/raster_invalidation_tracking.cc:1-250.
// Includes, namespaces, Oilpan allocation and Visitor tracing map to Rust
// modules and ordinary ownership. The invalidation ordering, region growth,
// JSON shape and pixel comparison remain here; rasterizing a PaintRecord into
// pixels is the injected raster-diagnostics service.

use foundation::StableSort;
use crate::{
    commit::geometry::Rect,
    cc::{base::region::Region, layers::layer::LayerDebugInfo},
    commit::{paint::CpuPaintRecord, skia_region::SkRegion},
    runtime::paint::RasterInvalidationTrackingServices,
};
/// cc::PaintRecord over the Skia backend.
type PaintRecord = CpuPaintRecord;
use foundation::{
    graphics_types::graphics::paint::display_item_client_types::DisplayItemClientId,
    PaintInvalidationReason,
};
pub use foundation::PaintInvalidationReasonToString;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

// Source: raster_invalidation_tracking.h:27-47.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RasterInvalidationInfo {
    // Comparison-only identity. It is never dereferenced after the client dies.
    pub client_id: DisplayItemClientId,
    pub client_debug_name: String,
    pub rect: Rect,
    pub reason: PaintInvalidationReason,
}

impl Default for RasterInvalidationInfo {
    fn default() -> Self {
        Self {
            client_id: 0,
            client_debug_name: String::new(),
            rect: Rect::default(),
            reason: PaintInvalidationReason::kLayout,
        }
    }
}

impl std::fmt::Display for RasterInvalidationInfo {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            output,
            "{}:{} rect={} reason={}",
            self.client_id,
            self.client_debug_name,
            self.rect.ToString(),
            PaintInvalidationReasonToString(self.reason)
        )
    }
}

// Source: raster_invalidation_tracking.h:49-57.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RasterUnderInvalidation {
    pub x: i32,
    pub y: i32,
    // Source TODO crbug.com/1351544: these remain packed SkColor values.
    pub old_pixel: u32,
    pub new_pixel: u32,
}

/// The N32 SkBitmap of raster_invalidation_tracking.cc:186-197: `width`
/// packed SkColor pixels per row, rows stored contiguously.
pub struct TrackingBitmap {
    pub width: i32,
    pub pixels: Vec<u32>,
}
impl TrackingBitmap {
    fn Row(&self, y: i32) -> &[u32] {
        let start = (y * self.width) as usize;
        &self.pixels[start..start + self.width as usize]
    }
    // Source: raster_invalidation_tracking.cc:204-209 (memcmp of one row).
    fn RowsEqual(&self, other: &Self, y: i32) -> bool {
        self.Row(y) == other.Row(y)
    }
    // Source: raster_invalidation_tracking.cc:207 (memset of one row).
    fn ClearRow(&mut self, y: i32) {
        let start = (y * self.width) as usize;
        let width = self.width as usize;
        self.pixels[start..start + width].fill(0);
    }
    fn Pixel(&self, x: i32, y: i32) -> u32 {
        self.pixels[(y * self.width + x) as usize]
    }
    fn SetPixel(&mut self, x: i32, y: i32, color: u32) {
        self.pixels[(y * self.width + x) as usize] = color;
    }
}

static SIMULATE_RASTER_UNDER_INVALIDATIONS: AtomicBool = AtomicBool::new(false);

// Source: raster_invalidation_tracking.h:59-119.
pub struct RasterInvalidationTracking {
    invalidations_: Vec<RasterInvalidationInfo>,
    last_painted_record_: Option<PaintRecord>,
    last_interest_rect_: Rect,
    invalidation_region_since_last_paint_: Region,
    under_invalidations_: Vec<RasterUnderInvalidation>,
    under_invalidation_record_: PaintRecord,
    runtime_: Arc<dyn RasterInvalidationTrackingServices>,
}

impl RasterInvalidationTracking {
    /// Independent injected raster-diagnostics capability; no owner or registry.
    pub fn new(runtime: Arc<dyn RasterInvalidationTrackingServices>) -> Self {
        Self {
            invalidations_: Vec::new(),
            last_painted_record_: None,
            last_interest_rect_: Rect::default(),
            invalidation_region_since_last_paint_: Region::default(),
            under_invalidations_: Vec::new(),
            under_invalidation_record_: PaintRecord::default(),
            runtime_: runtime,
        }
    }

    // Source: raster_invalidation_tracking.cc:25-27.
    pub fn SimulateRasterUnderInvalidations(enable: bool) {
        SIMULATE_RASTER_UNDER_INVALIDATIONS.store(enable, Ordering::Relaxed);
    }

    // Source: raster_invalidation_tracking.cc:29-32.
    pub fn ShouldAlwaysTrack(runtime: &Arc<dyn RasterInvalidationTrackingServices>) -> bool {
        runtime.PaintUnderInvalidationCheckingEnabled()
            || Self::IsTracingRasterInvalidations(runtime)
    }

    // Source: raster_invalidation_tracking.cc:34-37.
    pub fn IsTracingRasterInvalidations(
        runtime: &Arc<dyn RasterInvalidationTrackingServices>,
    ) -> bool {
        runtime.IsTracingRasterInvalidations()
    }

    // Source: raster_invalidation_tracking.cc:39-59.
    pub fn AddInvalidation(
        &mut self,
        client_id: DisplayItemClientId,
        debug_name: &str,
        rect: Rect,
        reason: PaintInvalidationReason,
    ) {
        if rect.IsEmpty() {
            return;
        }
        self.invalidations_.push(RasterInvalidationInfo {
            client_id,
            client_debug_name: debug_name.to_owned(),
            rect,
            reason,
        });

        // Some antialiasing effects overflow the invalidation rectangle.
        let expanded = Rect::FromBounds(
            rect.x().saturating_sub(1),
            rect.y().saturating_sub(1),
            rect.right().saturating_add(1),
            rect.bottom().saturating_add(1),
        );
        self.invalidation_region_since_last_paint_.Union(&expanded);
    }

    pub fn HasInvalidations(&self) -> bool {
        !self.invalidations_.is_empty()
    }
    pub fn Invalidations(&self) -> &[RasterInvalidationInfo] {
        &self.invalidations_
    }
    pub fn ClearInvalidations(&mut self) {
        self.invalidations_.clear();
    }

    // Source: raster_invalidation_tracking.cc:61-80.
    fn CompareRasterInvalidationInfo(
        first: &RasterInvalidationInfo,
        second: &RasterInvalidationInfo,
    ) -> std::cmp::Ordering {
        second
            .rect
            .width()
            .cmp(&first.rect.width())
            .then_with(|| second.rect.height().cmp(&first.rect.height()))
            .then_with(|| second.rect.x().cmp(&first.rect.x()))
            .then_with(|| second.rect.y().cmp(&first.rect.y()))
            .then_with(|| {
                first
                    .client_debug_name
                    .encode_utf16()
                    .cmp(second.client_debug_name.encode_utf16())
            })
            .then_with(|| first.reason.cmp(&second.reason))
    }

    // Source: raster_invalidation_tracking.cc:82-126.
    pub fn AsJSON(&self, json: &mut serde_json::Value, detailed: bool) {
        if !self.invalidations_.is_empty() {
            let mut sorted = self.invalidations_.clone();
            sorted.stable_sort_by(Self::CompareRasterInvalidationInfo);
            let values = if detailed {
                sorted
            } else {
                let mut visible = Vec::new();
                for info in sorted {
                    if visible
                        .iter()
                        .all(|previous: &RasterInvalidationInfo| !previous.rect.Contains(info.rect))
                    {
                        visible.push(info);
                    }
                }
                visible
            };
            json["invalidations"] = serde_json::Value::Array(
                values
                    .iter()
                    .map(|value| {
                        let rect = [
                            value.rect.x(),
                            value.rect.y(),
                            value.rect.width(),
                            value.rect.height(),
                        ];
                        if detailed {
                            serde_json::json!({
                                "object": value.client_debug_name,
                                "rect": rect,
                                "reason": PaintInvalidationReasonToString(value.reason)
                            })
                        } else {
                            serde_json::json!(rect)
                        }
                    })
                    .collect(),
            );
        }
        if !self.under_invalidations_.is_empty() {
            json["underInvalidations"] = serde_json::Value::Array(
                self.under_invalidations_
                    .iter()
                    .map(|value| {
                        serde_json::json!({
                            "x": value.x,
                            "y": value.y,
                            "oldPixel": SkColorNameForLayoutTree(value.old_pixel),
                            "newPixel": SkColorNameForLayoutTree(value.new_pixel)
                        })
                    })
                    .collect(),
            );
        }
    }

    // Source: raster_invalidation_tracking.cc:128-139.
    pub fn AddToLayerDebugInfo<N: Copy + Default>(&self, debug_info: &mut LayerDebugInfo<N>) {
        for info in &self.invalidations_ {
            if !info.rect.IsEmpty() {
                debug_info
                    .invalidations
                    .push(crate::cc::layers::layer::Invalidation {
                        rect: info.rect,
                        reason: PaintInvalidationReasonToString(info.reason),
                        client: info.client_debug_name.clone(),
                    });
            }
        }
    }

    // Source: raster_invalidation_tracking.cc:156-248.
    pub fn CheckUnderInvalidations(
        &mut self,
        layer_debug_name: &str,
        new_record: PaintRecord,
        new_interest_rect: Rect,
    ) {
        let old_interest_rect = self.last_interest_rect_;
        let mut invalidation_region = Region::default();
        if !SIMULATE_RASTER_UNDER_INVALIDATIONS.load(Ordering::Relaxed) {
            invalidation_region.Assign(&self.invalidation_region_since_last_paint_);
        }
        let old_record = self.last_painted_record_.take();
        self.last_painted_record_ = Some(new_record.clone());
        self.last_interest_rect_ = new_interest_rect;
        self.invalidation_region_since_last_paint_.Clear();
        let Some(old_record) = old_record else {
            return;
        };

        let mut rect = old_interest_rect;
        rect.Intersect(new_interest_rect);
        if rect.IsEmpty() {
            return;
        }
        let Some(old_bitmap) = self.runtime_.Rasterize(&old_record, rect) else {
            return;
        };
        let Some(mut new_bitmap) = self.runtime_.Rasterize(&new_record, rect) else {
            return;
        };

        let mut mismatching_pixels = 0;
        const K_MAX_MISMATCHES_TO_REPORT: i32 = 50;
        for bitmap_y in 0..rect.height() {
            if old_bitmap.RowsEqual(&new_bitmap, bitmap_y) {
                new_bitmap.ClearRow(bitmap_y);
                continue;
            }
            let layer_y = bitmap_y + rect.y();
            for bitmap_x in 0..rect.width() {
                let layer_x = bitmap_x + rect.x();
                let old_pixel = old_bitmap.Pixel(bitmap_x, bitmap_y);
                let new_pixel = new_bitmap.Pixel(bitmap_x, bitmap_y);
                if PixelsDiffer(old_pixel, new_pixel)
                    && !invalidation_region
                        .Contains(&crate::commit::geometry::Point::new(layer_x, layer_y))
                {
                    if mismatching_pixels < K_MAX_MISMATCHES_TO_REPORT {
                        self.under_invalidations_.push(RasterUnderInvalidation {
                            x: layer_x,
                            y: layer_y,
                            old_pixel,
                            new_pixel,
                        });
                        self.runtime_.LogUnderInvalidation(
                            layer_debug_name,
                            layer_x,
                            layer_y,
                            old_pixel,
                            new_pixel,
                        );
                    } else if mismatching_pixels == K_MAX_MISMATCHES_TO_REPORT {
                        self.runtime_.LogMoreUnderInvalidations();
                    }
                    mismatching_pixels += 1;
                    new_bitmap.SetPixel(bitmap_x, bitmap_y, 0xffa00000);
                } else {
                    new_bitmap.SetPixel(bitmap_x, bitmap_y, 0x00000000);
                }
            }
        }
        if mismatching_pixels == 0 {
            return;
        }
        self.under_invalidation_record_ = self.runtime_.BuildUnderInvalidationRecord(
            std::mem::take(&mut self.under_invalidation_record_),
            new_bitmap,
            rect,
        );
    }

    pub fn UnderInvalidationRecord(&self) -> PaintRecord {
        self.under_invalidation_record_.clone()
    }
}

// Source: raster_invalidation_tracking.cc:141-147.
fn PixelComponentsDiffer(first: u8, second: u8) -> bool {
    if first == 0 || first == 255 || second == 0 || second == 255 {
        return first != second;
    }
    first.abs_diff(second) > 2
}

// Source: raster_invalidation_tracking.cc:149-154.
fn PixelsDiffer(first: u32, second: u32) -> bool {
    [24, 16, 8, 0]
        .into_iter()
        .any(|shift| PixelComponentsDiffer((first >> shift) as u8, (second >> shift) as u8))
}

// Source: raster_invalidation_tracking.cc:121-122 serializes the pixels with
// Color::FromSkColor(..).NameForLayoutTreeAsText() (color.cc:1113-1124);
// SkColor is ARGB.
fn SkColorNameForLayoutTree(pixel: u32) -> String {
    let a = pixel >> 24;
    let r = (pixel >> 16) & 255;
    let g = (pixel >> 8) & 255;
    let b = pixel & 255;
    if a == 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct RuntimeState {
        // The rows Rasterize returns, in call order (old record, new record).
        rows: Vec<Vec<u32>>,
        rasterize_calls: usize,
        build_calls: usize,
        overlay: Vec<u32>,
        logs: Vec<(String, i32, i32, u32, u32)>,
        more_logs: usize,
    }

    struct Runtime(Arc<Mutex<RuntimeState>>);

    impl RasterInvalidationTrackingServices for Runtime {
        fn PaintUnderInvalidationCheckingEnabled(&self) -> bool {
            true
        }

        fn IsTracingRasterInvalidations(&self) -> bool {
            false
        }

        fn Rasterize(
            &self,
            _record: &PaintRecord,
            rect: Rect,
        ) -> Option<TrackingBitmap> {
            let mut state = self.0.lock().unwrap();
            state.rasterize_calls += 1;
            let row = state.rows.remove(0);
            Some(TrackingBitmap {
                width: rect.width(),
                pixels: row[rect.x() as usize..rect.right() as usize].to_vec(),
            })
        }

        fn BuildUnderInvalidationRecord(
            &self,
            previous: PaintRecord,
            overlay: TrackingBitmap,
            _rect: Rect,
        ) -> PaintRecord {
            let mut state = self.0.lock().unwrap();
            state.build_calls += 1;
            state.overlay = overlay.pixels;
            previous
        }

        fn LogUnderInvalidation(&self, name: &str, x: i32, y: i32, old: u32, new: u32) {
            self.0
                .lock()
                .unwrap()
                .logs
                .push((name.to_owned(), x, y, old, new));
        }

        fn LogMoreUnderInvalidations(&self) {
            self.0.lock().unwrap().more_logs += 1;
        }
    }

    fn tracking() -> (RasterInvalidationTracking, Arc<Mutex<RuntimeState>>) {
        let state = Arc::new(Mutex::new(RuntimeState::default()));
        (
            RasterInvalidationTracking::new(Arc::new(Runtime(state.clone()))),
            state,
        )
    }

    #[test]
    fn json_name_order_uses_utf16_code_units_like_code_unit_compare() {
        let (mut tracking, _) = tracking();
        let rect = Rect::FromXYWH(0, 0, 1, 1);
        tracking.AddInvalidation(1, "\u{e000}", rect, PaintInvalidationReason::kLayout);
        tracking.AddInvalidation(2, "\u{10000}", rect, PaintInvalidationReason::kLayout);

        let mut json = serde_json::json!({});
        tracking.AsJSON(&mut json, true);

        assert_eq!(json["invalidations"][0]["object"], "\u{10000}");
        assert_eq!(json["invalidations"][1]["object"], "\u{e000}");
    }

    #[test]
    fn compact_json_omits_rectangles_contained_by_an_earlier_sorted_rect() {
        let (mut tracking, _) = tracking();
        tracking.AddInvalidation(
            1,
            "large",
            Rect::FromXYWH(0, 0, 10, 10),
            PaintInvalidationReason::kLayout,
        );
        tracking.AddInvalidation(
            2,
            "small",
            Rect::FromXYWH(2, 3, 4, 5),
            PaintInvalidationReason::kLayout,
        );

        let mut json = serde_json::json!({});
        tracking.AsJSON(&mut json, false);

        assert_eq!(json, serde_json::json!({"invalidations": [[0, 0, 10, 10]]}));
    }

    #[test]
    fn detailed_json_preserves_source_field_names_and_rect_order() {
        let (mut tracking, _) = tracking();
        tracking.AddInvalidation(
            7,
            "client",
            Rect::FromXYWH(1, 2, 3, 4),
            PaintInvalidationReason::kLayout,
        );

        let mut json = serde_json::json!({});
        tracking.AsJSON(&mut json, true);

        assert_eq!(
            json,
            serde_json::json!({
                "invalidations": [{
                    "object": "client",
                    "rect": [1, 2, 3, 4],
                    "reason": "geometry"
                }]
            })
        );
    }

    #[test]
    fn under_invalidation_colors_follow_layout_tree_hex_serialization() {
        assert_eq!(SkColorNameForLayoutTree(0xff123456), "#123456");
        assert_eq!(SkColorNameForLayoutTree(0x7fabcdef), "#ABCDEF7F");
    }

    #[test]
    fn pixel_component_comparison_is_strict_at_saturation_and_tolerant_inside() {
        assert!(!PixelComponentsDiffer(10, 12));
        assert!(PixelComponentsDiffer(10, 13));
        assert!(PixelComponentsDiffer(0, 1));
        assert!(PixelComponentsDiffer(254, 255));
        assert!(!PixelsDiffer(0x7f102030, 0x80112131));
        assert!(PixelsDiffer(0xff102030, 0xfe102030));
    }

    #[test]
    fn under_invalidation_uses_expanded_damage_then_clears_it_for_next_paint() {
        let (mut tracking, state) = tracking();
        let record = PaintRecord::default;
        let old = vec![0xff101010; 5];
        let mut changed = vec![0xff101010; 5];
        changed[2] = 0xff202020;
        changed[4] = 0xff202020;
        let mut changed_again = changed.clone();
        changed_again[2] = 0xff303030;
        state.lock().unwrap().rows = vec![old, changed.clone(), changed, changed_again];

        tracking.CheckUnderInvalidations("layer", record(), Rect::FromXYWH(0, 0, 5, 1));
        assert_eq!(state.lock().unwrap().rasterize_calls, 0);

        tracking.AddInvalidation(
            7,
            "client",
            Rect::FromXYWH(1, 0, 1, 1),
            PaintInvalidationReason::kLayout,
        );
        tracking.CheckUnderInvalidations("layer", record(), Rect::FromXYWH(0, 0, 5, 1));

        let mut json = serde_json::json!({});
        tracking.AsJSON(&mut json, true);
        assert_eq!(json["underInvalidations"].as_array().unwrap().len(), 1);
        assert_eq!(json["underInvalidations"][0]["x"], 4);
        assert_eq!(state.lock().unwrap().overlay, [0, 0, 0, 0, 0xffa00000]);

        tracking.CheckUnderInvalidations("layer", record(), Rect::FromXYWH(0, 0, 5, 1));
        let mut json = serde_json::json!({});
        tracking.AsJSON(&mut json, true);
        assert_eq!(json["underInvalidations"].as_array().unwrap().len(), 2);
        assert_eq!(json["underInvalidations"][1]["x"], 2);

        let state = state.lock().unwrap();
        assert_eq!(state.rasterize_calls, 4);
        assert_eq!(state.build_calls, 2);
        assert_eq!(state.logs.len(), 2);
        assert_eq!(state.more_logs, 0);
    }
}
