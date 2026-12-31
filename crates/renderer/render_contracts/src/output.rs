use std::any::Any;

/// Host-visible N32 byte layout. Concrete Skia implementations convert this
/// value inside the renderer package; the browser/window embedding does not
/// depend on either Skia crate's pixel-format vocabulary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    Rgba8888,
    Bgra8888,
    Bgrx8888,
}

/// Storage supplied by the embedding. The renderer borrows its pixels while
/// drawing and returns the same owner after the synchronous Render call.
pub trait HostPixelStorage: Any {
    fn pixels(&self) -> &[u32];
    fn pixels_mut(&mut self) -> &mut [u32];
    fn into_any(self: Box<Self>) -> Box<dyn Any>;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderUpdate {
    pub direct_root_target: bool,
    pub passes: usize,
    pub quads: usize,
    pub damage_pixels: usize,
    pub tile_quads: usize,
    pub picture_quads: usize,
    pub solid_quads: usize,
    pub render_pass_quads: usize,
    pub tile_ns: u64,
    pub tile_image_ns: u64,
    pub tile_draw_ns: u64,
    pub tile_source_pixels: u64,
    pub tile_target_pixels: u64,
    pub tile_linear_quads: usize,
    pub tile_fractional_source_quads: usize,
    pub tile_scaled_quads: usize,
    pub tile_blended_quads: usize,
    pub tile_integer_translation_quads: usize,
    pub picture_ns: u64,
    pub solid_ns: u64,
    pub render_pass_ns: u64,
    pub render_pass_setup_ns: u64,
    pub render_pass_blit_ns: u64,
    pub render_pass_restore_ns: u64,
    pub backdrop_readback_ns: u64,
    pub backdrop_filter_ns: u64,
    pub backdrop_filter_alloc_ns: u64,
    pub backdrop_filter_build_ns: u64,
    pub backdrop_filter_snapshot_ns: u64,
    pub backdrop_filter_draw_ns: u64,
    pub backdrop_filter_restore_ns: u64,
    pub backdrop_filter_finish_ns: u64,
    pub backdrop_clip_ns: u64,
    pub backdrop_composite_ns: u64,
    pub render_pass_blit_quads: usize,
    pub render_pass_pixels: u64,
    pub transparent_render_pass_quads: usize,
    pub target_create_ns: u64,
    pub target_clear_ns: u64,
    pub target_finish_ns: u64,
}
