// Source: components/viz/service/display/software_renderer.h:1-140
// Source: components/viz/service/display/software_renderer.cc:1-1119
//! SoftwareRenderer execution through the source-aligned `skia` Canvas.
//!
//! DirectRenderer schedules the passes. This backend binds the host output,
//! retains pass pixels and flushes draw queues. A failed frame invalidates
//! both retained pixels and the filter cache before the next bind.
#![allow(non_snake_case)]

use crate::{
    adapter::*, IPicturePlaybackEngine, IRenderPassFilterEngine, IVideoSamplingEngine,
    PendingClear, PicturePlaybackEngine, RenderPassFilterEngine, RenderTarget, SoftwareRenderer,
    VideoSamplingEngine,
};
use foundation::{FlatMap, FlatSet, IdMap};
use gfx::geometry::{PointF, Rect, Size};
use render_contracts::{RenderPassRequirements, RenderUpdate, RendererBackend, RendererSettings};
use skia::{
    raster_target::{PixelFormat, RasterTarget},
    src::core::{
        SkBlendMode::SkBlendMode,
        SkColor::{SK_ColorBLUE, SK_ColorTRANSPARENT},
        SkPaint::SkPaint,
    },
};
use software_contracts::{raster_error, rect, PassBacking};
use std::{collections::BTreeMap, io};
use viz::adapter::{AggregatedRenderPass, VizOutput};
use viz_common::draw_quad::{QuadMaterial, RenderPassId};

impl PendingClear {
    // cpp: components/viz/service/display/software_renderer.cc:218-228,263-265.
    // Opaque passes cover their damage. Chromium paints blue behind them
    // only in debug builds to expose missed coverage.
    fn ForPass(needs_clear: bool, transparent: bool, scissor: Option<Rect>) -> Option<Self> {
        if !needs_clear {
            return None;
        }
        let color = if transparent {
            SK_ColorTRANSPARENT
        } else if cfg!(debug_assertions) {
            SK_ColorBLUE
        } else {
            return None;
        };
        Some(Self { color, scissor })
    }

    // cpp: components/viz/service/display/software_renderer.cc:203-216.
    pub(super) fn ClearCanvas(&self, target: &mut RasterTarget<'_>) -> io::Result<()> {
        let result = if let Some(bounds) = self.scissor {
            let mut paint = SkPaint::default();
            paint.setColor(self.color);
            paint.setBlendMode(SkBlendMode::kSrc);
            unsafe { target.draw_rect(&rect(bounds), &paint) }
        } else {
            target.clear(self.color)
        };
        result.map_err(|error| raster_error("translated framebuffer clear failed", error))
    }
}

fn CanDrawRootDirect(
    destination: Rect,
    output: Rect,
    target_bounds: Rect,
    target_row_stride: usize,
) -> bool {
    target_row_stride >= target_bounds.width().max(0) as usize
        && destination == target_bounds
        && output == target_bounds
}

impl Default for SoftwareRenderer {
    fn default() -> Self {
        Self::with_fonts(Default::default())
    }
}

impl SoftwareRenderer {
    pub fn with_fonts(fonts: raster::FontRenderSettings) -> Self {
        Self::new(
            Box::new(PicturePlaybackEngine::with_fonts(fonts)),
            Box::new(RenderPassFilterEngine::default()),
            Box::new(VideoSamplingEngine),
        )
    }

    /// Use these services throughout this display's lifetime, including retry.
    pub fn new(
        pictures: Box<dyn IPicturePlaybackEngine>,
        filters: Box<dyn IRenderPassFilterEngine>,
        video: Box<dyn IVideoSamplingEngine>,
    ) -> Self {
        Self {
            pictures,
            filters,
            video,
            render_pass_bitmaps: IdMap::default(),
            video_bypass_passes: FlatSet::default(),
            settings: RendererSettings::default(),
            update: RenderUpdate::default(),
            current_pass: None,
            current_rect: Rect::default(),
            scissor_rect: None,
            profile_input: false,
            framebuffer_damage: IdMap::default(),
            drawn_damage: IdMap::default(),
            pending_draws: Vec::new(),
            pending_clear: None,
            frame_target: None,
            direct_root_pass: None,
        }
    }
}

impl RendererBackend for SoftwareRenderer {
    type Target = RenderTarget;

    fn Configure(&mut self, settings: &RendererSettings) {
        self.settings = settings.clone();
    }

    fn ValidateTarget(&self, input: &VizOutput, target: &RenderTarget) -> io::Result<Size> {
        validate_target(input, target)?;
        Ok(Size::new(target.width as i32, target.height as i32))
    }

    fn CanPassBeDrawnDirectly(&self, id: RenderPassId) -> bool {
        self.video_bypass_passes.contains(&id)
    }

    fn CanPartialSwap(&self) -> bool {
        true
    }

    fn BeginDrawingFrame(&mut self, input: &VizOutput) -> io::Result<()> {
        self.update = RenderUpdate::default();
        self.video_bypass_passes.clear();
        self.profile_input = browser_tracing::profile_input();
        self.framebuffer_damage.clear();
        self.drawn_damage.clear();
        // Source: components/viz/service/display/skia_renderer.cc:2051-2055.
        if self.settings.disable_render_pass_bypassing {
            return Ok(());
        }
        // SkiaRenderer bypasses a one-quad RenderPass and draws its content
        // with the consuming RPDQ transform. This is especially important for
        // video: Y and UV must be sampled at the final device resolution
        // before color conversion, rather than materialized into a 1x RGB
        // backing and scaled afterward.
        // Source: components/viz/service/display/skia_renderer.cc:2075-2312,3346-3359.
        let mut candidates = FlatMap::new();
        for pass in input.Frame().RenderPasses() {
            let [quad] = pass.Quads() else { continue };
            if matches!(
                quad.material,
                QuadMaterial::Texture {
                    is_video_frame: true,
                    ..
                }
            ) && input.RootDestination(pass.RenderPassId()).is_none()
            {
                candidates.insert(pass.RenderPassId(), pass);
            }
        }
        if candidates.is_empty() {
            return Ok(());
        }
        // The backing decision applies to the whole pass. A single consumer
        // requiring a mask, intermediate pass or unsupported transform vetoes
        // bypass for every reference, regardless of their order.
        for parent in input.Frame().RenderPasses() {
            let root = input.RootDestination(parent.RenderPassId()).is_some();
            for quad in parent.Quads() {
                let QuadMaterial::CompositorRenderPass {
                    render_pass_id,
                    mask_resource_id,
                    ..
                } = &quad.material
                else {
                    continue;
                };
                let Some(child) = candidates.get(render_pass_id) else {
                    continue;
                };
                if root
                    && mask_resource_id.0 == 0
                    && Self::CanBypassVideoRenderPass(parent, quad, child)
                {
                    self.video_bypass_passes.insert(*render_pass_id);
                } else {
                    self.video_bypass_passes.remove(render_pass_id);
                    candidates.remove(render_pass_id);
                }
            }
        }
        Ok(())
    }

    fn FinishDrawingFrame(&mut self) -> io::Result<()> {
        if self.current_pass.is_some() || !self.pending_draws.is_empty() {
            return Err(io::Error::other(
                "translated renderer ended a frame with an unfinished render pass",
            ));
        }
        self.video_bypass_passes.clear();
        Ok(())
    }

    fn BindFrameTarget(&mut self, input: &VizOutput, target: RenderTarget) -> io::Result<()> {
        if self.frame_target.is_some() {
            return Err(io::Error::other(
                "translated renderer already has a bound frame target",
            ));
        }
        self.direct_root_pass = None;
        let full_bounds = Rect::FromXYWH(0, 0, target.width as i32, target.height as i32);
        let mut roots = input.Frame().RenderPasses().iter().filter_map(|pass| {
            input
                .RootDestination(pass.RenderPassId())
                .map(|destination| (pass, destination))
        });
        let direct = roots.next().and_then(|(pass, destination)| {
            if roots.next().is_some()
                || !CanDrawRootDirect(
                    destination,
                    pass.OutputRect(),
                    full_bounds,
                    target.row_stride,
                )
            {
                return None;
            }
            Some(pass.RenderPassId())
        });
        if let Some(id) = direct {
            // OutputSurface::GetCurrentFramebufferDamage, output_surface.h:229-237.
            // DirectRenderer unions this with the current pass damage.
            if !target.framebuffer_damage.IsEmpty() {
                self.framebuffer_damage
                    .insert(id, target.framebuffer_damage);
            }
            self.direct_root_pass = Some(id);
            self.update.direct_root_target = true;
        } else {
            for pass in input.Frame().RenderPasses() {
                if input.RootDestination(pass.RenderPassId()).is_some()
                    && self
                        .render_pass_bitmaps
                        .get(&pass.RenderPassId())
                        .is_none_or(|backing| backing.drawn_rect != pass.OutputRect())
                {
                    self.framebuffer_damage
                        .insert(pass.RenderPassId(), pass.OutputRect());
                }
            }
        }
        self.frame_target = Some(target);
        Ok(())
    }

    fn ReleaseFrameTarget(
        &mut self,
        input: &VizOutput,
    ) -> io::Result<(RenderUpdate, RenderTarget)> {
        let mut target = self
            .frame_target
            .take()
            .ok_or_else(|| io::Error::other("translated renderer has no bound frame target"))?;
        if self.direct_root_pass.take().is_none() {
            publish(
                input,
                &mut target,
                &self.render_pass_bitmaps,
                &self.drawn_damage,
            )?;
        }
        Ok((self.update, target))
    }

    fn IsRootFrameTarget(&self, id: RenderPassId) -> bool {
        self.direct_root_pass == Some(id)
    }

    fn EnsureScissorTestDisabled(&mut self) {
        self.scissor_rect = None;
    }

    fn SetScissorTestRect(&mut self, rect: Rect) {
        self.scissor_rect = Some(rect);
    }

    fn BeginDrawingRenderPass(
        &mut self,
        pass: &AggregatedRenderPass,
        needs_clear: bool,
        update: Rect,
        viewport: Size,
    ) -> io::Result<()> {
        if self.current_pass.is_some() || !self.pending_draws.is_empty() {
            return Err(io::Error::other(
                "translated renderer began a render pass before finishing the previous pass",
            ));
        }
        if self.direct_root_pass == Some(pass.RenderPassId()) {
            if self.frame_target.is_none() {
                return Err(io::Error::other(
                    "translated root render pass has no bound host target",
                ));
            }
        } else {
            let backing = self
                .render_pass_bitmaps
                .get_mut(&pass.RenderPassId())
                .ok_or_else(|| io::Error::other("translated render-pass bitmap not allocated"))?;
            backing.set_origin(pass.OutputRect().x(), pass.OutputRect().y());
        }
        self.current_pass = Some(pass.RenderPassId());
        self.current_rect = pass.OutputRect();
        self.drawn_damage.insert(
            pass.RenderPassId(),
            Rect::FromXYWH(
                update.x() + pass.OutputRect().x(),
                update.y() + pass.OutputRect().y(),
                update.width(),
                update.height(),
            ),
        );
        if update == Rect::FromXYWH(0, 0, viewport.width(), viewport.height()) {
            self.EnsureScissorTestDisabled();
        } else {
            self.SetScissorTestRect(update);
        }
        self.pending_clear = PendingClear::ForPass(
            needs_clear,
            pass.has_transparent_background,
            self.scissor_rect,
        );
        self.update.passes += 1;
        Ok(())
    }

    fn DidChangeVisibility(&mut self, visible: bool) {
        if !visible {
            self.filters.ClearBackdrops();
        }
    }

    fn UpdateRenderPassTextures(
        &mut self,
        _input: &VizOutput,
        requirements: &BTreeMap<RenderPassId, RenderPassRequirements>,
    ) -> io::Result<()> {
        self.filters.RetainBackdrops(requirements);
        self.render_pass_bitmaps.retain(|id, backing| {
            requirements.get(id).is_some_and(|required| {
                backing.rect().width() >= required.size.width()
                    && backing.rect().height() >= required.size.height()
            })
        });
        Ok(())
    }

    fn AllocateRenderPassResourceIfNeeded(
        &mut self,
        id: RenderPassId,
        requirements: &RenderPassRequirements,
    ) -> io::Result<()> {
        if self.render_pass_bitmaps.contains_key(&id) {
            return Ok(());
        }
        let mut allocation = browser_tracing::span("renderer", "Renderer.Skia.AllocatePass");
        allocation.set("width", requirements.size.width() as f64);
        allocation.set("height", requirements.size.height() as f64);
        self.render_pass_bitmaps.insert(
            id,
            PassBacking::new(Rect::FromXYWH(
                0,
                0,
                requirements.size.width(),
                requirements.size.height(),
            ))?,
        );
        Ok(())
    }

    fn IsRenderPassResourceAllocated(&self, id: RenderPassId) -> bool {
        self.render_pass_bitmaps.contains_key(&id)
    }

    fn GetRenderPassBackingPixelSize(&self, id: RenderPassId) -> Size {
        self.render_pass_bitmaps
            .get(&id)
            .map_or(Size::default(), |backing| backing.rect().size())
    }

    fn SetRenderPassBackingDrawnRect(&mut self, id: RenderPassId, value: Rect) {
        if let Some(backing) = self.render_pass_bitmaps.get_mut(&id) {
            backing.drawn_rect = value;
        }
    }

    fn GetRenderPassBackingDrawnRect(&self, id: RenderPassId) -> Rect {
        self.render_pass_bitmaps
            .get(&id)
            .map_or(Rect::default(), |backing| backing.drawn_rect)
    }

    fn DoDrawQuad(
        &mut self,
        _input: &VizOutput,
        _pass: &AggregatedRenderPass,
        index: usize,
        draw_region: Option<&[PointF; 4]>,
    ) -> io::Result<()> {
        self.QueueDrawQuad(index, draw_region);
        Ok(())
    }

    fn FinishDrawingRenderPass(
        &mut self,
        input: &VizOutput,
        pass: &AggregatedRenderPass,
    ) -> io::Result<()> {
        let Some(id) = self.current_pass.take() else {
            return Ok(());
        };
        if id != pass.RenderPassId() {
            return Err(io::Error::other(
                "translated renderer finished a different render pass",
            ));
        }
        let draws = std::mem::take(&mut self.pending_draws);
        let pending_clear = self.pending_clear.take();
        if self.direct_root_pass == Some(id) {
            let mut frame_target = self
                .frame_target
                .take()
                .ok_or_else(|| io::Error::other("translated root target disappeared"))?;
            let width = frame_target.width as i32;
            let height = frame_target.height as i32;
            let row_bytes = frame_target
                .row_stride
                .checked_mul(4)
                .ok_or_else(|| io::Error::other("translated root row byte overflow"))?;
            let format = target_format(frame_target.format);
            let result = self.DrawPendingIntoTarget(
                input,
                pass,
                draws,
                pending_clear,
                frame_target.pixels.as_mut_slice(),
                width,
                height,
                row_bytes,
                format,
            );
            self.frame_target = Some(frame_target);
            return result;
        }
        let mut backing = self
            .render_pass_bitmaps
            .remove(&id)
            .ok_or_else(|| io::Error::other("translated active pass backing disappeared"))?;
        let rect = backing.rect();
        let result = self.DrawPendingIntoTarget(
            input,
            pass,
            draws,
            pending_clear,
            backing.pixels_mut(),
            rect.width(),
            rect.height(),
            rect.width() as usize * 4,
            PixelFormat::N32,
        );
        if result.is_ok() {
            backing.drawn_rect = self.current_rect;
        }
        let old = self.render_pass_bitmaps.insert(id, backing);
        debug_assert!(old.is_none());
        result
    }

    fn GetCurrentFramebufferDamage(&self, id: RenderPassId) -> Rect {
        self.framebuffer_damage
            .get(&id)
            .copied()
            .unwrap_or_default()
    }

    fn AbortDrawingFrame(&mut self) {
        self.video_bypass_passes.clear();
        self.current_pass = None;
        self.pending_draws.clear();
        self.pending_clear = None;
        self.render_pass_bitmaps.clear();
        self.filters.ClearBackdrops();
        self.framebuffer_damage.clear();
        self.drawn_damage.clear();
        self.frame_target = None;
        self.direct_root_pass = None;
    }
}

#[cfg(test)]
mod tests {
    use super::{CanDrawRootDirect, PendingClear, PixelFormat, RasterTarget, SK_ColorBLUE};
    use gfx::geometry::Rect;

    #[test]
    fn opaque_pass_clear_is_debug_only() {
        assert!(PendingClear::ForPass(false, true, None).is_none());
        let clear = PendingClear::ForPass(true, false, None);
        assert_eq!(
            clear.map(|op| op.color),
            cfg!(debug_assertions).then_some(SK_ColorBLUE)
        );
    }

    #[test]
    fn transparent_pass_clears_only_the_update_and_preserves_row_padding() {
        let mut pixels = [u32::MAX; 8];
        for (scissor, expected) in [
            (Some(Rect::FromXYWH(1, 0, 2, 1)), [1, 0, 0, 1, 1, 1, 1, 1]),
            (None, [0, 0, 0, 1, 0, 0, 0, 1]),
        ] {
            let mut target = RasterTarget::new(
                bytemuck::cast_slice_mut(&mut pixels),
                3,
                2,
                16,
                PixelFormat::Bgra8888,
                None,
            )
            .unwrap();
            PendingClear::ForPass(true, true, scissor)
                .unwrap()
                .ClearCanvas(&mut target)
                .unwrap();
            target.finish().unwrap();
            assert_eq!(pixels, expected.map(|x| x * u32::MAX));
        }
    }

    #[test]
    fn direct_root_accepts_padded_host_stride() {
        let full = Rect::FromXYWH(0, 0, 1280, 720);
        assert!(CanDrawRootDirect(full, full, full, 1280));
        assert!(CanDrawRootDirect(full, full, full, 1344));
        assert!(!CanDrawRootDirect(full, full, full, 1279));
    }

    #[test]
    fn direct_root_requires_one_full_output_plane() {
        let full = Rect::FromXYWH(0, 0, 1280, 720);
        assert!(!CanDrawRootDirect(
            Rect::FromXYWH(0, 86, 1280, 634),
            full,
            full,
            1280,
        ));
        assert!(!CanDrawRootDirect(
            full,
            Rect::FromXYWH(0, 0, 1280, 700),
            full,
            1280,
        ));
    }
}
