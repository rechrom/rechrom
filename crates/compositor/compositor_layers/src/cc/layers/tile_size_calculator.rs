//! cc::TileSizeCalculator (cc/layers/tile_size_calculator.cc): tile-size selection for CPU, GPU, and raw-draw raster paths.

use compositor_tree::geometry::Size;

const kTileRoundUp: i32 = 64;
const kGpuDefaultTileRoundUp: i32 = 32;
const kTileMinimalAlignment: i32 = 4;
const kBorderTexels: i32 = 1;

fn round_up(n: i32, multiple: i32) -> i32 {
    let remainder = n % multiple;
    if remainder == 0 {
        n
    } else if n > 0 {
        n + multiple - remainder
    } else {
        n - remainder
    }
}

fn ScaleToCeiledSize(size: Size, scale: f32) -> Size {
    Size::new(
        (size.width() as f32 * scale).ceil() as i32,
        (size.height() as f32 * scale).ceil() as i32,
    )
}

fn ApplyDsfAdjustment(device_pixels_size: Size, dsf: f32) -> Size {
    let content_size_in_dips = ScaleToCeiledSize(device_pixels_size, 1.0 / dsf);
    ScaleToCeiledSize(content_size_in_dips, dsf)
}

fn AdjustGpuTileSize(
    mut tile_width: i32,
    mut tile_height: i32,
    max_tile_size: Size,
    min_height_for_gpu_raster_tile: i32,
) -> Size {
    tile_width += 2 * kBorderTexels;
    tile_height += 2 * kBorderTexels;
    tile_width = round_up(tile_width, kGpuDefaultTileRoundUp);
    tile_height = round_up(tile_height, kGpuDefaultTileRoundUp);
    tile_height = tile_height.max(min_height_for_gpu_raster_tile);
    if max_tile_size.width() != 0 && max_tile_size.height() != 0 {
        tile_width = tile_width.min(max_tile_size.width());
        tile_height = tile_height.min(max_tile_size.height());
    }
    Size::new(tile_width, tile_height)
}

fn CalculateGpuTileSize(
    base_tile_size: Size,
    content_bounds: Size,
    max_tile_size: Size,
    min_height_for_gpu_raster_tile: i32,
) -> Size {
    let tile_width = base_tile_size.width();
    let mut divisor = 4;
    if content_bounds.width() <= base_tile_size.width() / 2 {
        divisor = 2;
    }
    if content_bounds.width() <= base_tile_size.width() / 4 {
        divisor = 1;
    }
    let tile_height = round_up(base_tile_size.height(), divisor) / divisor;
    AdjustGpuTileSize(
        tile_width,
        tile_height,
        max_tile_size,
        min_height_for_gpu_raster_tile,
    )
}

fn CalculateGpuRawDrawTileSize(
    base_tile_size: Size,
    content_bounds: Size,
    max_tile_size: Size,
    min_height_for_gpu_raster_tile: i32,
    raw_draw_tile_size_factor: f64,
) -> Size {
    const kMinBaseTileSize: i32 = 2280;
    let mut tile_size = base_tile_size
        .width()
        .max(base_tile_size.height())
        .max(kMinBaseTileSize);
    tile_size = (tile_size as f64 * raw_draw_tile_size_factor).ceil() as i32;
    let content_area = content_bounds.width() as u64 * content_bounds.height() as u64;
    if content_area <= tile_size as u64 * tile_size as u64 {
        return AdjustGpuTileSize(
            content_bounds.width(),
            content_bounds.height(),
            max_tile_size,
            min_height_for_gpu_raster_tile,
        );
    }
    AdjustGpuTileSize(
        tile_size.min(content_bounds.width()),
        tile_size.min(content_bounds.height()),
        max_tile_size,
        min_height_for_gpu_raster_tile,
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TileSizeParams {
    pub max_texture_size: i32,
    pub use_gpu_rasterization: bool,
    pub device_scale_factor: f32,
    pub max_tile_size: Size,
    pub min_height_for_gpu_raster_tile: i32,
    pub gpu_raster_max_texture_size: Size,
    pub max_untiled_layer_size: Size,
    pub default_tile_size: Size,
    pub content_bounds: Size,
    pub is_using_raw_draw: bool,
    pub raw_draw_tile_size_factor: f64,
}

// Kept: cc::TileSizeCalculator::CalculateTileSize (cc/layers/tile_size_calculator.cc).
/// Called on a cache miss for a tiled layer. The same inputs must produce
/// the same size. Backdrop masks always use the full content bounds.
pub trait ITileSizeEngine {
    fn CalculateTileSize(&self, params: &TileSizeParams) -> Size;
}

/// Only the resident layer owns the last result. An engine can serve many layers.
#[derive(Default)]
pub(crate) struct TileSizeCache {
    params: TileSizeParams,
    size: Size,
}

impl TileSizeCache {
    pub(crate) fn CalculateTileSize(
        &mut self,
        engine: &dyn ITileSizeEngine,
        params: TileSizeParams,
    ) -> Size {
        if self.params != params {
            self.size = engine.CalculateTileSize(&params);
            self.params = params;
        }
        self.size
    }
}

pub struct TileSizeEngine;

impl ITileSizeEngine for TileSizeEngine {
    fn CalculateTileSize(&self, params: &TileSizeParams) -> Size {
        let content_bounds = params.content_bounds;
        let (mut default_tile_width, mut default_tile_height);
        if params.use_gpu_rasterization {
            let max_tile_size = params.max_tile_size;
            let mut base_tile_size = ApplyDsfAdjustment(
                params.gpu_raster_max_texture_size,
                params.device_scale_factor,
            );
            let mut default_tile_size;
            if params.is_using_raw_draw {
                default_tile_size = CalculateGpuRawDrawTileSize(
                    base_tile_size,
                    content_bounds,
                    max_tile_size,
                    params.min_height_for_gpu_raster_tile,
                    params.raw_draw_tile_size_factor,
                );
            } else {
                default_tile_size = CalculateGpuTileSize(
                    base_tile_size,
                    content_bounds,
                    max_tile_size,
                    params.min_height_for_gpu_raster_tile,
                );
                if content_bounds.width() > default_tile_size.width() {
                    base_tile_size =
                        Size::new((base_tile_size.width() + 1) / 2, base_tile_size.height());
                    default_tile_size = CalculateGpuTileSize(
                        base_tile_size,
                        content_bounds,
                        max_tile_size,
                        params.min_height_for_gpu_raster_tile,
                    );
                }
            }
            default_tile_width = default_tile_size.width();
            default_tile_height = default_tile_size.height();
        } else {
            let max_untiled_content_width = params.max_untiled_layer_size.width();
            let max_untiled_content_height = params.max_untiled_layer_size.height();
            default_tile_width = params.default_tile_size.width();
            default_tile_height = params.default_tile_size.height();
            if content_bounds.width() < default_tile_width {
                default_tile_height = max_untiled_content_height;
            }
            if content_bounds.height() < default_tile_height {
                default_tile_width = max_untiled_content_width;
            }
            if content_bounds.width() < max_untiled_content_width
                && content_bounds.height() < max_untiled_content_height
            {
                default_tile_height = max_untiled_content_height;
                default_tile_width = max_untiled_content_width;
            }
        }
        let mut tile_width = default_tile_width;
        let mut tile_height = default_tile_height;
        if content_bounds.width() < default_tile_width {
            tile_width = round_up(content_bounds.width(), kTileRoundUp).min(default_tile_width);
        }
        if content_bounds.height() < default_tile_height {
            tile_height = round_up(content_bounds.height(), kTileRoundUp).min(default_tile_height);
        }
        tile_width = round_up(tile_width, kTileMinimalAlignment).min(params.max_texture_size);
        tile_height = round_up(tile_height, kTileMinimalAlignment).min(params.max_texture_size);
        Size::new(tile_width, tile_height)
    }
}

#[cfg(test)]
mod tests {
    use super::round_up;

    #[test]
    fn round_up_matches_signed_source_semantics() {
        assert_eq!(round_up(65, 64), 128);
        assert_eq!(round_up(64, 64), 64);
        assert_eq!(round_up(-65, 64), -64);
    }
}
