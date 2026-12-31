//! Call-scoped cc::RasterSource playback. No concrete target, allocation
//! owner, clip stack, or display list storage crosses into a child.
pub use cc_paint::{ContentDisplayItemList, CpuPaintCanvas, RasterPlaybackParams};
use gfx::{
    color4f::Color4f,
    geometry::{Rect, Size, Vector2dF},
};
use std::io;

/// Geometry resolved for one tile. The recording scale belongs to the
/// recorded source, independently of the device raster transform.
#[derive(Clone, Copy)]
pub struct SourcePlayback {
    pub content_rect: Rect,
    pub playback_rect: Rect,
    pub size: Size,
    pub translation: Vector2dF,
    pub scale: Vector2dF,
    pub recording_scale_factor: f32,
    pub requires_clear: bool,
    pub background: Color4f,
}

/// Device-space edge band. Pixels inside the inner rect remain untouched.
pub struct OpaqueRasterRects {
    pub outer: Rect,
    pub inner: Rect,
}

// Kept: cc::RasterSource::ClearForOpaqueRaster geometry, impl in opaque_raster
pub trait IOpaqueRasterEngine: Send + Sync {
    fn ClearRects(
        &self,
        source: &SourcePlayback,
        recording_scale: Vector2dF,
    ) -> Option<OpaqueRasterRects>;
}

/// Operations used by RasterSource::PlaybackToCanvas before drawing the
/// list. The target owner unwinds the saved clip on both success and failure.
// Kept: cc::RasterSource playback target, impl in paint_canvas
pub trait RasterCanvas {
    fn Clear(&mut self, color: Color4f, band: Option<OpaqueRasterRects>) -> io::Result<()>;
    fn SaveAndClip(&mut self, content: Rect, playback: Rect);
    fn Transform(&mut self, translation: Vector2dF, scale: Vector2dF);
}

// Kept: cc::RasterSource playback preamble, impl in raster_source
pub trait IRasterSourceEngine: Send + Sync {
    /// Return false when the playback rect misses the tile.
    fn Prepare(&self, canvas: &mut dyn RasterCanvas, source: SourcePlayback) -> io::Result<bool>;
}

// Kept: cc::RasterSource::PlaybackDisplayListToCanvas, impl in display_list
pub trait IDisplayListEngine: Send + Sync {
    fn Raster(
        &self,
        list: &ContentDisplayItemList,
        canvas: &mut dyn CpuPaintCanvas,
        params: &mut RasterPlaybackParams<'_>,
        repeat: i32,
    ) -> io::Result<()>;
}
