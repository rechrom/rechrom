//! Derive device-space clear bands for translated or scaled opaque tiles.
#![allow(non_snake_case)]
use gfx::{geometry::Vector2dF, Rect, ScaleToCeiledSize};
use paint_artifact::cc::paint::clear_for_opaque_raster::CalculateClearForOpaqueRasterRects;
use raster_contracts::{IOpaqueRasterEngine, OpaqueRasterRects, SourcePlayback};

pub struct OpaqueRasterEngine;

impl IOpaqueRasterEngine for OpaqueRasterEngine {
    // cc/raster/raster_source.cc:44-67,152-155. Content bounds use
    // device scale. Edge opacity uses the scale relative to the recording.
    fn ClearRects(
        &self,
        source: &SourcePlayback,
        recording_scale: Vector2dF,
    ) -> Option<OpaqueRasterRects> {
        let size = ScaleToCeiledSize(source.size, source.scale.x(), source.scale.y());
        let mut outer = Rect::default();
        let mut inner = Rect::default();
        CalculateClearForOpaqueRasterRects(
            &source.translation,
            &recording_scale,
            &size,
            &source.content_rect,
            &source.playback_rect,
            &mut outer,
            &mut inner,
        )
        .then_some(OpaqueRasterRects { outer, inner })
    }
}
