use crate::RasterTarget;
use image_resource::PaintImageId;
use std::{collections::BTreeMap, io};
use viz_common::{compositor_render_pass::FrameValueTypes, ScrollOffsetMap, SoftwareFrameValues};

pub type PictureList = <SoftwareFrameValues as FrameValueTypes>::PictureDisplayItemList;

/// Source: components/viz/common/quads/picture_draw_quad.h:29-50.
/// Geometry is already applied to the target. No list or image is copied.
pub struct PicturePlayback<'a> {
    pub list: &'a PictureList,
    pub nearest_neighbor: bool,
    pub scrolls: &'a ScrollOffsetMap,
    pub opacity: f32,
    pub image_animation_map: &'a BTreeMap<PaintImageId, usize>,
}

/// Replay synchronously into the clipped, transformed pass canvas.
// Kept: SoftwareRenderer PictureDrawQuad replay, impl in picture_playback.
pub trait IPicturePlaybackEngine {
    fn Replay(
        &mut self,
        target: &mut RasterTarget<'_>,
        picture: PicturePlayback<'_>,
    ) -> io::Result<()>;
}
