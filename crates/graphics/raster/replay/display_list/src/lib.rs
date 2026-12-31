//! Synchronous cc display-list playback on an already prepared canvas.
#![allow(non_snake_case)]
use raster_contracts::{
    ContentDisplayItemList, CpuPaintCanvas, IDisplayListEngine, RasterPlaybackParams,
};
use std::io;

pub struct DisplayListEngine;

impl IDisplayListEngine for DisplayListEngine {
    // cc/raster/raster_source.cc:123-135. Keep the provider and scroll map
    // live across repetitions. DisplayItemList::Raster owns its clip query,
    // empty-list exit and folding trace (cc/paint/display_item_list.cc:94-128).
    fn Raster(
        &self,
        list: &ContentDisplayItemList,
        canvas: &mut dyn CpuPaintCanvas,
        params: &mut RasterPlaybackParams<'_>,
        repeat: i32,
    ) -> io::Result<()> {
        for _ in 0..repeat.max(1) {
            list.RasterWithParams(canvas, params);
        }
        Ok(())
    }
}
