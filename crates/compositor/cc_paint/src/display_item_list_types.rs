//! Paint-owned values and platform raster operations used by the translated
//! `cc::DisplayItemList`. The list, visual-rect bookkeeping and RTree remain in
//! cc; PaintOp storage, SkCanvas playback and solid-color analysis stay in the
//! external Paint/raster implementation that owns those values.

use crate::geometry::Vector2dF;

// Source dependency: cc/paint/directly_composited_image_info.h:14-19.
#[derive(Clone, Copy)]
pub struct DirectlyCompositedImageInfo {
    pub default_raster_scale: Vector2dF,
    pub nearest_neighbor: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayPaintOpType {
    Save,
    Restore,
    Translate,
    Concat,
    DrawImageRect,
    DrawRecord,
    DrawTextBlob,
    Other,
}

pub fn DirectlyCompositedImageInfo(
    src_width: f32,
    src_height: f32,
    dst_width: f32,
    dst_height: f32,
    nearest_neighbor: bool,
) -> DirectlyCompositedImageInfo {
    DirectlyCompositedImageInfo {
        default_raster_scale: Vector2dF::new(src_width / dst_width, src_height / dst_height),
        nearest_neighbor,
    }
}
