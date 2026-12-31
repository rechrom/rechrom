//! CPU renderer for Viz display passes using Skia Canvas.
//! Owns host-readable surfaces and delegates picture playback, filtering
//! and video sampling to services selected by the display.
mod adapter;
mod drawing;
mod engine;
mod materials;
mod passes;
mod surface;
mod target;

use foundation::{FlatSet, IdMap};
use gfx::geometry::{PointF, Rect};
use render_contracts::{RenderUpdate, RendererSettings};
use skia::src::core::SkColor::SkColor;
use viz_common::draw_quad::RenderPassId;

pub use pass_filters::{
    Backdrop, BackdropMask, Foreground, IRenderPassFilterEngine, RenderPassFilterEngine,
};
pub use picture_playback::{IPicturePlaybackEngine, PicturePlayback, PicturePlaybackEngine};
pub use software_contracts::{PassBacking, PictureList, RasterTarget};
#[cfg(all(target_vendor = "apple", feature = "metal_surface"))]
pub use surface::MetalSurface;
pub use surface::{BackendCapabilities, BackendPreference, RenderSurface, RenderSurfaceDescriptor};
pub use target::{
    readback_rgba, swizzle_bgra_to_rgba, HostPixelStorage, PixelFormat, PixelStorage, RenderTarget,
};
pub use video_sampling::{IVideoSamplingEngine, VideoSamplingEngine};

struct PendingDraw {
    index: usize,
    draw_region: Option<[PointF; 4]>,
    scissor_rect: Option<Rect>,
}

// The software backend executes the pass after queueing its quads. Capture
// the update scissor before individual quads change the renderer's scissor.
struct PendingClear {
    color: SkColor,
    scissor: Option<Rect>,
}

/// Per-display CPU output, pass resources and draw services.
pub struct SoftwareRenderer {
    pictures: Box<dyn IPicturePlaybackEngine>,
    filters: Box<dyn IRenderPassFilterEngine>,
    video: Box<dyn IVideoSamplingEngine>,
    render_pass_bitmaps: IdMap<RenderPassId, PassBacking>,
    video_bypass_passes: FlatSet<RenderPassId>,
    settings: RendererSettings,
    update: RenderUpdate,
    current_pass: Option<RenderPassId>,
    current_rect: Rect,
    scissor_rect: Option<Rect>,
    profile_input: bool,
    framebuffer_damage: IdMap<RenderPassId, Rect>,
    drawn_damage: IdMap<RenderPassId, Rect>,
    pending_draws: Vec<PendingDraw>,
    pending_clear: Option<PendingClear>,
    frame_target: Option<RenderTarget>,
    direct_root_pass: Option<RenderPassId>,
}
