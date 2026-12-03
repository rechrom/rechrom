//! Raster backend capabilities.
// Source: cc/trees/raster_capabilities.h:13-35. The formats are viz::SharedImageFormat
// values, shared with the main side's decoded images.

use compositor_values::shared_image_format::{SharedImageFormat, SinglePlaneFormat};

#[derive(Clone, Copy, Debug)]
pub struct RasterCapabilities {
    pub use_gpu_rasterization: bool,
    pub can_use_msaa: bool,
    pub max_texture_size: i32,
    pub tile_format: SharedImageFormat,
    pub tile_overlay_candidate: bool,
    pub ui_rgba_format: SharedImageFormat,
}

impl Default for RasterCapabilities {
    fn default() -> Self {
        Self {
            use_gpu_rasterization: false,
            can_use_msaa: false,
            max_texture_size: 0,
            tile_format: SinglePlaneFormat::kRGBA_8888,
            tile_overlay_candidate: false,
            ui_rgba_format: SinglePlaneFormat::kRGBA_8888,
        }
    }
}
