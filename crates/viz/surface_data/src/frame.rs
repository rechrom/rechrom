use crate::{CoreSurfaceId as SurfaceId, SurfaceRange};
use base_containers::{FlatMap, FlatSet};
use gfx::geometry::Rect;
use viz_common::{draw_quad::RenderPassId, CompositorFrame};

// Source: components/viz/service/surfaces/surface.h:340-359
// Source: components/viz/service/surfaces/surface.cc:476-492
pub struct FrameData {
    pub frame: CompositorFrame,
    pub frame_index: u32,
    pub submission: u64,
    pub producer_token: u32,
    pub damage_start_token: Option<u32>,
    pub damage_continuous: bool,
    pub pending_damage: FlatMap<RenderPassId, Rect>,
    pub activation_dependencies: FlatSet<SurfaceId>,
    pub referenced_surfaces: Vec<SurfaceRange>,
    pub acknowledged: bool,
    pub frame_drawn: bool,
    pub will_be_notified_of_presentation: bool,
}
impl FrameData {
    pub fn SendAckIfNeeded(&mut self) -> bool {
        if self.acknowledged {
            false
        } else {
            self.acknowledged = true;
            true
        }
    }
}
