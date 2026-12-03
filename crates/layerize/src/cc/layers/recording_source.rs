// Translation status: complete
// Copyright 2014 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: cc/layers/recording_source.h:1-89;
//         cc/layers/recording_source.cc:1-166.
// Rust modules replace includes, guards, exports and namespaces.

use super::content_layer_client::ContentLayerClient;
use crate::{
    adapter::{
        geometry::{Rect, Size},
        layer_tree_impl::Color4f,
        main_layer::LayerContext,
    },
    cc::base::{invalidation_region::InvalidationRegion, region::Region},
    commit::{
        paint::{display_item_list_types::DirectlyCompositedImageInfo, ContentDisplayItemList},
        skia_region::SkRegion,
        MainFamily,
    },
    runtime::paint_services::CpuMainPaintServices,
};
// cc::RasterSource and its partial-raster replay value (cc_raster).
pub use cc_raster::raster_source::{PartialRasterFullReplay, RasterSourceStorage};
use std::sync::{Arc, RwLock};

/// The recorded cc::DisplayItemList (cc/paint/display_item_list.h).
pub type DisplayItemList = ContentDisplayItemList<SkRegion>;

// Source: cc/layers/recording_source.cc:18-24.
const kMaxOpsToAnalyzeForLayer: usize = 10;

// Source: cc/layers/recording_source.cc:63,85 (gfx::Rect(size_)).
pub fn LayerRect(size: Size) -> Rect {
    Rect::new(0, 0, size.width(), size.height())
}

// Source: cc/layers/recording_source.cc:161-163
// (gfx::ScaleToRoundedRect(gfx::Rect(size_), recording_scale_factor_)).
pub fn ScaleToRoundedLayerRect(size: Size, scale: f32) -> Rect {
    Rect::new(
        0,
        0,
        (size.width() as f32 * scale).round() as i32,
        (size.height() as f32 * scale).round() as i32,
    )
}

// Source: cc/layers/recording_source.h:25-31,60-85.
// RecordingSource owns the display-list Arc and invalidation accumulator. Its
// RasterSource is the cc_raster value read by the impl tilings; playback and
// pixels stay with the raster service.
pub struct RecordingSource {
    recorded_bounds_: Rect,
    size_: Size,
    slow_down_raster_scale_factor_for_debug_: i32,
    requires_clear_: bool,
    is_solid_color_: bool,
    can_use_recorded_bounds_: bool,
    force_update_: bool,
    solid_color_: Color4f,
    background_color_: Color4f,
    display_list_: Option<Arc<DisplayItemList>>,
    recording_scale_factor_: f32,
    directly_composited_image_info_: Option<DirectlyCompositedImageInfo>,
    invalidation_: InvalidationRegion<SkRegion>,
    full_replays_for_partial_raster_: Vec<PartialRasterFullReplay>,
}

// Source: cc/layers/recording_source.h:27-31;
//         cc/layers/recording_source.cc:28-29.
impl Default for RecordingSource {
    fn default() -> Self {
        Self {
            recorded_bounds_: Rect::default(),
            size_: Size::default(),
            slow_down_raster_scale_factor_for_debug_: 0,
            requires_clear_: false,
            is_solid_color_: false,
            can_use_recorded_bounds_: false,
            force_update_: false,
            solid_color_: Color4f::default(),
            background_color_: Color4f::default(),
            display_list_: None,
            recording_scale_factor_: 1.0,
            directly_composited_image_info_: None,
            invalidation_: InvalidationRegion::new(),
            full_replays_for_partial_raster_: Vec::new(),
        }
    }
}

impl RecordingSource {
    pub fn new() -> Self {
        Self::default()
    }

    // Source: cc/layers/recording_source.h:33-36;
    //         cc/layers/recording_source.cc:67-115.
    pub fn Update<'c>(
        &mut self,
        layer_size: Size,
        recording_scale_factor: f32,
        client: &mut dyn ContentLayerClient<DisplayItemList, LayerContext<'c, MainFamily>>,
        invalidation: &mut Region<SkRegion>,
        context: &mut LayerContext<'c, MainFamily>,
    ) -> bool {
        self.invalidation_.Swap(invalidation);
        self.invalidation_.Clear();
        if self.size_ == layer_size && invalidation.IsEmpty() && !self.force_update_ {
            return false;
        }
        self.size_ = layer_size;
        self.recording_scale_factor_ = recording_scale_factor;
        // Attribution of the display-list half of PictureLayer::Update; a span
        // only, no work moves.
        let mut trace = browser_tracing::span("layerize", "Layerize.RecordingSource.Update");
        let display_list = client.PaintContentsToDisplayList(context);
        let same_display_list = match (&self.display_list_, &display_list) {
            (None, None) => true,
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            _ => false,
        };
        trace.set("new_display_list", !same_display_list as u8 as f64);
        if same_display_list {
            assert!(!self.force_update_);
            return true;
        }
        self.force_update_ = false;
        let layer_rect = LayerRect(self.size_);
        let mut new_recorded_bounds = layer_rect;
        if self.can_use_recorded_bounds_ {
            if let Some(display_list_bounds) = display_list
                .as_ref()
                .expect("source display_list->bounds()")
                .bounds()
            {
                new_recorded_bounds.Intersect(display_list_bounds);
            }
        }
        if self.display_list_.as_ref().is_some_and(|old| {
            display_list
                .as_ref()
                .expect("source display_list->NeedsAdditionalInvalidationForLCDText")
                .NeedsAdditionalInvalidationForLCDText(old)
        }) {
            invalidation.AssignRect(layer_rect);
        } else if new_recorded_bounds != self.recorded_bounds_ {
            let _bounds_trace = browser_tracing::span(
                "layerize",
                "Layerize.RecordingSource.UpdateInvalidationForRecordedBounds",
            );
            self.UpdateInvalidationForRecordedBounds(
                self.recorded_bounds_,
                new_recorded_bounds,
                invalidation,
            );
        }
        self.recorded_bounds_ = new_recorded_bounds;
        self.display_list_ = display_list;
        self.FinishDisplayItemListUpdate(context.DerivedServices());
        true
    }

    // Source: cc/layers/recording_source.h:37-43,45-50.
    pub fn size(&self) -> Size {
        self.size_
    }
    pub fn display_list(&self) -> Option<&DisplayItemList> {
        self.display_list_.as_deref()
    }
    pub fn SetEmptyBounds(&mut self) {
        self.size_ = Size::default();
        self.is_solid_color_ = false;
        self.recorded_bounds_ = Rect::default();
        self.display_list_ = None;
        self.full_replays_for_partial_raster_.clear();
    }
    pub fn SetSlowdownRasterScaleFactor(&mut self, factor: i32) {
        self.slow_down_raster_scale_factor_for_debug_ = factor;
    }
    pub fn SetBackgroundColor(&mut self, background_color: Color4f) {
        self.background_color_ = background_color;
    }
    pub fn SetRequiresClear(&mut self, requires_clear: bool) {
        self.requires_clear_ = requires_clear;
    }
    pub fn SetCanUseRecordedBounds(&mut self, can_use_recorded_bounds: bool) {
        if self.can_use_recorded_bounds_ == can_use_recorded_bounds {
            return;
        }
        self.can_use_recorded_bounds_ = can_use_recorded_bounds;
        self.size_ = Size::default();
    }
    pub fn SetNeedsDisplayRect(&mut self, layer_rect: Rect) {
        if !layer_rect.IsEmpty() {
            let mut clamped = layer_rect;
            clamped.Intersect(LayerRect(self.size_));
            self.invalidation_.Union(clamped);
        }
    }
    pub fn SetNeedsFullReplayForPartialRaster(
        &mut self,
        outer: Rect,
        inner: Rect,
        replay_rect: Rect,
    ) {
        if { static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *ENV_SWITCH.get_or_init(|| std::env::var_os("RECHROM_TRACE_PARTIAL_RASTER").is_some()) } {
            eprintln!(
                "partial-full-replay-set outer={:?} inner={:?} replay={:?}",
                outer, inner, replay_rect
            );
        }
        self.full_replays_for_partial_raster_
            .push(PartialRasterFullReplay {
                outer,
                inner,
                replay_rect,
            });
    }
    pub fn ClearNeedsFullReplayForPartialRaster(&mut self) {
        self.full_replays_for_partial_raster_.clear();
    }
    pub fn set_force_update(&mut self) {
        self.force_update_ = true;
    }
    // Source: cc/layers/recording_source.cc:146-148 (CreateRasterSource) with
    // its friend constructor RasterSource(const RecordingSource*)
    // (cc/raster/raster_source.cc:26-40): the immutable metadata values the
    // recording owns; the display-list lease stays shared.
    pub fn CreateRasterSource(&self) -> Arc<RasterSourceStorage<SkRegion>> {
        if { static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *ENV_SWITCH.get_or_init(|| std::env::var_os("RECHROM_TRACE_PARTIAL_RASTER").is_some()) } {
            eprintln!(
                "partial-full-replay-source count={} requires_clear={}",
                self.full_replays_for_partial_raster_.len(),
                self.requires_clear_
            );
        }
        let source = RasterSourceStorage {
            display_list: self.display_list_.clone(),
            background_color: self.background_color_,
            requires_clear: self.requires_clear_,
            is_solid_color: self.is_solid_color_,
            solid_color: self.solid_color_,
            recorded_bounds: self.recorded_bounds_,
            size: self.size_,
            slow_down_raster_scale_factor_for_debug: self.slow_down_raster_scale_factor_for_debug_,
            recording_scale_factor: self.recording_scale_factor_,
            directly_composited_image_info: self.directly_composited_image_info_.clone(),
            full_replays_for_partial_raster: self.full_replays_for_partial_raster_.clone(),
            debug_name: RwLock::new(String::new()),
        };
        debug_assert!(
            source.recorded_bounds.IsEmpty()
                || Rect::new(0, 0, source.size.width(), source.size.height())
                    .Contains(source.recorded_bounds)
        );
        Arc::new(source)
    }

    // Source: cc/layers/recording_source.h:52-58.
    pub fn recorded_bounds(&self) -> &Rect {
        &self.recorded_bounds_
    }
    pub fn is_solid_color(&self) -> bool {
        self.is_solid_color_
    }
    pub fn directly_composited_image_info(&self) -> Option<&DirectlyCompositedImageInfo> {
        self.directly_composited_image_info_.as_ref()
    }

    // Source: cc/layers/recording_source.h:75-78;
    //         cc/layers/recording_source.cc:31-58.
    fn UpdateInvalidationForRecordedBounds(
        &self,
        old_recorded_bounds: Rect,
        new_recorded_bounds: Rect,
        invalidation: &mut Region<SkRegion>,
    ) {
        let mut newly_exposed_region = Region::new(new_recorded_bounds);
        newly_exposed_region.Subtract(&old_recorded_bounds);
        invalidation.Union(&newly_exposed_region);
        let mut no_longer_exposed_region = Region::new(old_recorded_bounds);
        no_longer_exposed_region.Subtract(&new_recorded_bounds);
        invalidation.Union(&no_longer_exposed_region);
    }
    // Source: cc/layers/recording_source.cc:45-58.
    fn FinishDisplayItemListUpdate(&mut self, services: &CpuMainPaintServices<SkRegion>) {
        services
            .Platform()
            .TraceScope("cc", "RecordingSource::FinishDisplayItemListUpdate", None);
        {
            let mut solid_trace = browser_tracing::span(
                "layerize",
                "Layerize.RecordingSource.DetermineIfSolidColor",
            );
            if browser_tracing::enabled() {
                solid_trace.set(
                    "ops",
                    self.display_list_
                        .as_ref()
                        .map_or(0, |list| list.TotalOpCount()) as f64,
                );
            }
            self.DetermineIfSolidColor(services);
        }
        let display_list = self.display_list_.as_ref().expect("display list");
        // DisplayItemList::EmitTraceSnapshot's TRACE_EVENT_OBJECT_SNAPSHOT
        // evaluates its traced value (every r-tree bound) only while the
        // snapshot categories are enabled.
        if services.Platform().TraceSnapshotsEnabled() {
            display_list.EmitTraceSnapshot();
        }
        self.directly_composited_image_info_ = display_list.GetDirectlyCompositedImageInfo();
        if self.directly_composited_image_info_.is_some() {
            self.SetRequiresClear(true);
        }
    }

    // Source: cc/layers/recording_source.h:80-84;
    //         cc/layers/recording_source.cc:150-166.
    fn DetermineIfSolidColor(&mut self, services: &CpuMainPaintServices<SkRegion>) {
        let display_list = self.display_list_.as_ref().expect("display list");
        self.is_solid_color_ = false;
        self.solid_color_ = Color4f::default();
        if display_list.TotalOpCount() > kMaxOpsToAnalyzeForLayer {
            return;
        }
        services.Platform().TraceScope(
            "cc",
            "RecordingSource::DetermineIfSolidColor",
            Some(display_list.TotalOpCount()),
        );
        self.is_solid_color_ = display_list.GetColorIfSolidInRect(
            ScaleToRoundedLayerRect(self.size_, self.recording_scale_factor_),
            &mut self.solid_color_,
            kMaxOpsToAnalyzeForLayer as i32,
        );
    }
}

// Source: cc/layers/recording_source.cc:166; cc/layers/recording_source.h:87-89.
// Namespace and include-guard closure map to this module boundary.
