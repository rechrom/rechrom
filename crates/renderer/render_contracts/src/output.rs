use std::{any::Any, ops::{Deref, DerefMut}};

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

/// A render-pass backing can temporarily exchange its owned pixels with the
/// host's native target. This is the translated SoftwareRenderer root-target
/// handoff: object identity and allocation ownership stay with the host.
pub enum PixelStorage {
    Owned(Vec<u32>),
    Host(Box<dyn HostPixelStorage>),
}

impl PixelStorage {
    pub fn owned(pixels: Vec<u32>) -> Self {
        Self::Owned(pixels)
    }

    pub fn host(storage: impl HostPixelStorage) -> Self {
        Self::Host(Box::new(storage))
    }

    pub fn into_host<T: Any>(self) -> Result<Box<T>, Box<dyn Any>> {
        match self {
            Self::Host(storage) => storage.into_any().downcast::<T>(),
            Self::Owned(pixels) => Err(Box::new(pixels)),
        }
    }

    pub fn as_slice(&self) -> &[u32] {
        self
    }

    pub fn as_mut_slice(&mut self) -> &mut [u32] {
        self
    }
}

impl Deref for PixelStorage {
    type Target = [u32];

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Owned(pixels) => pixels,
            Self::Host(storage) => storage.pixels(),
        }
    }
}

impl DerefMut for PixelStorage {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Self::Owned(pixels) => pixels,
            Self::Host(storage) => storage.pixels_mut(),
        }
    }
}

/// A host-supplied pixel target. The selected backend borrows the storage
/// for one draw and returns the target to the caller.
pub struct PixelTarget {
    pub width: u32,
    pub height: u32,
    pub row_stride: usize,
    pub format: PixelFormat,
    /// Move-only output storage bound directly as the root framebuffer.
    pub pixels: PixelStorage,
    /// Extra output pixels to restore from this aggregate, in device coordinates.
    pub framebuffer_damage: gfx::geometry::Rect,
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
