// Copyright 2012 The Chromium Authors. BSD-style license.
//! CPU translation of components/viz/service/display/direct_renderer.{h,cc}.
//! Root identity is supplied by VizOutput::RootDestination: each supplied root
//! is a host composition plane, rather than assuming only the final pass is root.
#![allow(non_snake_case)]
use crate::{
    IDirectRendererEngine, IQuadOrderEngine, IRenderPassPlanningEngine, PassDamage,
    RendererBackend, RendererSettings,
};
use gfx::geometry::{Rect, Size};
use render_contracts::{shared, RenderPassRequirements, RenderUpdate};
use std::{collections::BTreeMap, io};
use viz::{
    adapter::{AggregatedRenderPass, VizOutput},
    common::quads::aggregated_render_pass::DrawQuad,
};
use viz_common::draw_quad::RenderPassId;

// Roots have already acquired their target before the root skip check.
// Child allocation remains lazy until its scissor is known to be nonempty.
#[derive(Clone, Copy)]
enum PassTarget<'a> {
    Root {
        damage: Rect,
        framebuffer_damage: Rect,
    },
    Child(&'a RenderPassRequirements),
}

// Source: components/viz/service/display/direct_renderer.h:136-152,351-451.
// DrawingFrame borrows the canonical aggregate; no pass/quad snapshot is retained.
pub struct DirectRendererEngine<B> {
    backend: B,
    settings: RendererSettings,
    planning: Box<dyn IRenderPassPlanningEngine>,
    order: Box<dyn IQuadOrderEngine>,
    use_partial_swap: bool,
    allow_undamaged_nonroot_render_pass_to_skip: bool,
    max_texture_size: i32,
    supports_viewporter: bool,
    device_viewport_size: Size,
    last_viewport_resize_time: Option<std::time::Instant>,
    last_root_render_pass_scissor_rect: Rect,
    visible: bool,
    initialized: bool,
    next_frame_needs_full_frame_redraw: bool,
    reshape_size: Option<Size>,
    output_surface_clip_rect: Option<Rect>,
    enlarge_pass_texture_amount: Size,
    total_pixels_rendered_this_frame: u64,
}
impl<B: RendererBackend> DirectRendererEngine<B> {
    pub fn with_backend(settings: RendererSettings, backend: B) -> Self {
        Self::new(
            settings, backend, Box::new(crate::RenderPassPlanningEngine), Box::new(crate::QuadOrderEngine),
        )
    }

    // Source: components/viz/service/display/direct_renderer.cc:86-106.
    pub fn new(
        settings: RendererSettings,
        mut backend: B,
        planning: Box<dyn IRenderPassPlanningEngine>,
        order: Box<dyn IQuadOrderEngine>,
    ) -> Self {
        // Source: components/viz/service/display/display.cc:531-542.
        backend.Configure(&settings);
        let mut engine = Self {
            backend,
            settings,
            planning,
            order,
            use_partial_swap: false,
            allow_undamaged_nonroot_render_pass_to_skip: true,
            max_texture_size: 0,
            supports_viewporter: false,
            device_viewport_size: Size::default(),
            last_viewport_resize_time: None,
            last_root_render_pass_scissor_rect: Rect::default(),
            visible: false,
            initialized: false,
            next_frame_needs_full_frame_redraw: false,
            reshape_size: None,
            output_surface_clip_rect: None,
            enlarge_pass_texture_amount: Size::default(),
            total_pixels_rendered_this_frame: 0,
        };
        engine.Initialize();
        engine.SetVisible(true);
        engine
    }
    fn Initialize(&mut self) {
        self.use_partial_swap = self.settings.partial_swap_enabled && self.backend.CanPartialSwap();
        self.initialized = true;
    }
    // Source: components/viz/service/display/direct_renderer.cc:137-151.
    pub fn SetOutputSurfaceClipRect(&mut self, rect: Rect) {
        self.output_surface_clip_rect = Some(rect)
    }
    fn SetVisible(&mut self, visible: bool) {
        assert!(self.initialized);
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        self.backend.DidChangeVisibility(visible)
    }
    pub fn ReallocatedFrameBuffers(&mut self) {
        self.next_frame_needs_full_frame_redraw = true
    }
    // Source: components/viz/service/display/direct_renderer.cc:158-198.
    fn DecideRenderPassAllocationsForFrame(
        &mut self,
        input: &VizOutput,
    ) -> io::Result<BTreeMap<RenderPassId, RenderPassRequirements>> {
        let mut requirements = BTreeMap::new();
        for pass in input.Frame().RenderPasses() {
            let root = input.RootDestination(pass.RenderPassId()).is_some();
            if root {
                if self.backend.IsRootFrameTarget(pass.RenderPassId()) {
                    continue;
                }
            } else if self.backend.CanPassBeDrawnDirectly(pass.RenderPassId()) {
                // Drop any previous backing. It cannot be reused when the
                // pass later needs pixels again, even if its damage is empty.
                continue;
            }
            let mut req = self
                .planning
                .CalculateRenderPassRequirements(pass, root, &self.settings);
            if !root {
                req.size = Size::new(
                    req.size
                        .width()
                        .saturating_add(self.enlarge_pass_texture_amount.width()),
                    req.size
                        .height()
                        .saturating_add(self.enlarge_pass_texture_amount.height()),
                );
            }
            requirements.insert(pass.RenderPassId(), req);
        }
        self.backend
            .UpdateRenderPassTextures(input, &requirements)?;
        Ok(requirements)
    }
}

impl<B: RendererBackend> IDirectRendererEngine<B::Target> for DirectRendererEngine<B> {
    fn ValidateTarget(&self, input: &VizOutput, target: &B::Target) -> io::Result<Size> {
        self.backend.ValidateTarget(input, target)
    }

    // Source: components/viz/service/display/direct_renderer.cc:200-217,233-238,263-291,357-376,391-395,410-449,472-489.
    // CPU output is fixed-size; overlay/ink/platform reshape branches are excluded.
    fn DrawFrame(
        &mut self,
        input: &VizOutput,
        viewport: Size,
        target: B::Target,
    ) -> io::Result<(RenderUpdate, B::Target)> {
        let result = self.DrawFrameInternal(input, viewport, target);
        if result.is_err() {
            self.next_frame_needs_full_frame_redraw = true;
            self.backend.AbortDrawingFrame();
        }
        result
    }
}

impl<B: RendererBackend> DirectRendererEngine<B> {
    fn DrawFrameInternal(
        &mut self,
        input: &VizOutput,
        viewport: Size,
        target: B::Target,
    ) -> io::Result<(RenderUpdate, B::Target)> {
        let profile_started = browser_tracing::profile_input().then(std::time::Instant::now);
        assert!(self.visible);
        let surface_size = self.CalculateSizeForOutputSurface(viewport);
        let reshape =
            self.reshape_size != Some(surface_size) || self.next_frame_needs_full_frame_redraw;
        self.reshape_size = Some(surface_size);
        self.next_frame_needs_full_frame_redraw = false;
        self.total_pixels_rendered_this_frame = 0;
        self.backend.BeginDrawingFrame(input)?;
        let began_at = profile_started.map(|_| std::time::Instant::now());
        // SoftwareRenderer binds SoftwareOutputDevice before allocating
        // non-root render-pass bitmaps. This also selects the single display
        // root that can draw straight into the host target.
        self.backend.BindFrameTarget(input, target)?;
        let bound_at = profile_started.map(|_| std::time::Instant::now());
        let requirements = self.DecideRenderPassAllocationsForFrame(input)?;
        // Multiple host roots remain a compatibility fallback until the
        // aggregator always materializes one display root. Only those roots
        // need intermediate resources.
        for pass in input.Frame().RenderPasses() {
            let id = pass.RenderPassId();
            if input.RootDestination(id).is_some() {
                if let Some(req) = requirements.get(&id) {
                    self.backend.AllocateRenderPassResourceIfNeeded(id, req)?;
                }
            }
        }
        let allocated_at = profile_started.map(|_| std::time::Instant::now());
        // Preserve aggregate dependency order. Each host root uses the source root
        // branch at its own position; roots are not moved behind later child passes.
        for pass in input.Frame().RenderPasses() {
            let root = input.RootDestination(pass.RenderPassId()).is_some();
            if !root {
                // A child omitted at allocation time is drawn by its consumers.
                if let Some(req) = requirements.get(&pass.RenderPassId()) {
                    self.DrawRenderPassAndExecuteCopyRequests(input, pass, PassTarget::Child(req))?;
                }
                continue;
            }
            let mut damage = pass.damage_rect;
            let surface = pass.output_rect;
            damage.Intersect(surface);
            // A CPU root plane can acquire a fresh bitmap without changing
            // the host viewport. Adapt OutputSurface reallocation semantics:
            // include backend framebuffer invalidation before the root skip.
            let framebuffer_damage = self
                .backend
                .GetCurrentFramebufferDamage(pass.RenderPassId());
            let backing_invalid = !self.backend.IsRootFrameTarget(pass.RenderPassId())
                && self
                    .backend
                    .GetRenderPassBackingDrawnRect(pass.RenderPassId())
                    != pass.output_rect;
            let skip = damage.IsEmpty()
                && framebuffer_damage.IsEmpty()
                && !backing_invalid
                && self.use_partial_swap
                && !reshape;
            let full = reshape || backing_invalid || (!self.use_partial_swap && !skip);
            if full {
                damage = surface
            }
            if !skip {
                self.DrawRenderPassAndExecuteCopyRequests(
                    input,
                    pass,
                    PassTarget::Root {
                        damage,
                        framebuffer_damage,
                    },
                )?
            }
        }
        let passes_at = profile_started.map(|_| std::time::Instant::now());

        self.backend.FinishDrawingFrame()?;
        let finished_at = profile_started.map(|_| std::time::Instant::now());
        let output = self.backend.ReleaseFrameTarget(input)?;
        if let Some(started) = profile_started {
            let began = began_at.unwrap();
            let allocated = allocated_at.unwrap();
            let bound = bound_at.unwrap();
            let passes = passes_at.unwrap();
            let finished = finished_at.unwrap();
            eprintln!(
                "direct-renderer-profile begin_ms={:.3} bind_ms={:.3} allocate_ms={:.3} passes_ms={:.3} finish_ms={:.3} release_ms={:.3}",
                (began - started).as_secs_f64() * 1000.,
                (bound - began).as_secs_f64() * 1000.,
                (allocated - bound).as_secs_f64() * 1000.,
                (passes - allocated).as_secs_f64() * 1000.,
                (finished - passes).as_secs_f64() * 1000.,
                finished.elapsed().as_secs_f64() * 1000.,
            );
        }
        Ok(output)
    }
    // Source: components/viz/service/display/direct_renderer.cc:123-129,517-564.
    fn MoveFromDrawToWindowSpace(pass: &AggregatedRenderPass, r: Rect) -> Rect {
        Rect::FromXYWH(
            r.x().saturating_sub(pass.output_rect.x()),
            r.y().saturating_sub(pass.output_rect.y()),
            r.width(),
            r.height(),
        )
    }
    fn SetScissorStateForQuad(
        backend: &mut B,
        pass: &AggregatedRenderPass,
        quad: &DrawQuad,
        scissor: Rect,
        use_scissor: bool,
    ) {
        let clip = shared(pass, quad).clip_rect;
        if use_scissor {
            let mut r = scissor;
            if let Some(clip) = clip {
                r.Intersect(clip)
            }
            backend.SetScissorTestRect(Self::MoveFromDrawToWindowSpace(pass, r));
            return;
        } else if let Some(clip) = clip {
            backend.SetScissorTestRect(Self::MoveFromDrawToWindowSpace(pass, clip));
            return;
        }
        backend.EnsureScissorTestDisabled()
    }
    // Source: components/viz/service/display/direct_renderer.cc:606-622.
    // cc623-702 copy requests cannot enter VizOutput (no copy capability).
    fn DrawRenderPassAndExecuteCopyRequests(
        &mut self,
        input: &VizOutput,
        pass: &AggregatedRenderPass,
        target: PassTarget<'_>,
    ) -> io::Result<()> {
        for _ in 0..self.settings.slow_down_compositing_scale_factor {
            self.DrawRenderPass(input, pass, target)?
        }
        Ok(())
    }
    // Source: components/viz/service/display/direct_renderer.cc:740-874.
    fn DrawRenderPass(
        &mut self,
        input: &VizOutput,
        pass: &AggregatedRenderPass,
        target: PassTarget<'_>,
    ) -> io::Result<()> {
        let mut trace = browser_tracing::span("renderer", "Renderer.DrawRenderPass");
        let root = matches!(target, PassTarget::Root { .. });
        trace.set("root", root as u8 as f64);
        trace.set("quads", pass.Quads().len() as f64);
        trace.set("width", pass.output_rect.width() as f64);
        trace.set("height", pass.output_rect.height() as f64);
        if self.CanSkipRenderPass(pass, root) {
            return Ok(());
        }
        let surface = pass.output_rect;
        let mut scissor = surface;
        if self.use_partial_swap {
            let damage = match target {
                PassTarget::Root {
                    damage,
                    framebuffer_damage,
                } => PassDamage::Root {
                    damage,
                    framebuffer_damage,
                },
                PassTarget::Child(_) => PassDamage::Child {
                    drawn_rect: self
                        .backend
                        .GetRenderPassBackingDrawnRect(pass.RenderPassId()),
                },
            };
            scissor.Intersect(
                self.planning
                    .ComputeScissorRectForRenderPass(input, pass, damage),
            );
        }
        if root {
            if let Some(clip) = self.output_surface_clip_rect {
                scissor.Intersect(clip)
            }
        }
        if !root && scissor.IsEmpty() {
            return Ok(());
        }
        if let PassTarget::Child(req) = target {
            self.backend
                .AllocateRenderPassResourceIfNeeded(pass.RenderPassId(), req)?;
            if !self
                .backend
                .IsRenderPassResourceAllocated(pass.RenderPassId())
            {
                return Ok(());
            }
        }
        self.total_pixels_rendered_this_frame +=
            scissor.width().max(0) as u64 * scissor.height().max(0) as u64;
        trace.set(
            "damage_pixels",
            scissor.width().max(0) as f64 * scissor.height().max(0) as f64,
        );
        let clipped = !scissor.Contains(surface);
        let clear = !root || self.settings.should_clear_root_render_pass;
        let update = Self::MoveFromDrawToWindowSpace(pass, if clipped { scissor } else { surface });
        let viewport = Size::new(surface.width(), surface.height());
        self.backend
            .BeginDrawingRenderPass(pass, clear, update, viewport)?;
        if root {
            self.last_root_render_pass_scissor_rect = scissor
        }
        if std::env::var_os("RECHROM_DIAG_STACKING").is_some() && root {
            eprintln!("root-quad-list count={}", pass.quad_list.len());
            for (index, quad) in pass.quad_list.iter().enumerate() {
                if quad.geometry.rect.y() < 220 {
                    let shared = quad
                        .geometry
                        .shared_quad_state
                        .and_then(|id| pass.TrySharedQuadState(id));
                    eprintln!(
                        "  quad index={} material={:?} rect={:?} visible={:?} layer={} opacity={} transform={:?}",
                        index,
                        std::mem::discriminant(&quad.material),
                        quad.geometry.rect,
                        quad.geometry.visible_rect,
                        shared.map_or(0, |state| state.layer_id),
                        shared.map_or(1.0, |state| state.opacity),
                        shared.map(|state| &state.quad_to_target_transform),
                    );
                }
            }
        }
        // Source: components/viz/service/display/direct_renderer.cc:566-584,805-850.
        // Apply scissor once per polygon, including when it yields several clips.
        let backend = &mut self.backend;
        self.order.DrawQuads(
            input,
            pass,
            if clipped { scissor } else { surface },
            &mut |index, fragments| {
                let quad = pass.Quads().get(index).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "quad index outside render pass")
                })?;
                Self::SetScissorStateForQuad(backend, pass, quad, scissor, clipped);
                let Some(fragments) = fragments else {
                    return backend.DoDrawQuad(input, pass, index, None);
                };
                for quad in fragments {
                    backend.DoDrawQuad(
                        input,
                        pass,
                        index,
                        Some(&[*quad.p1(), *quad.p2(), *quad.p3(), *quad.p4()]),
                    )?;
                }
                Ok(())
            },
        )?;
        self.backend.FinishDrawingRenderPass(input, pass)?;
        if !root
            && self
                .backend
                .GetRenderPassBackingDrawnRect(pass.RenderPassId())
                != pass.output_rect
        {
            debug_assert_eq!(scissor, pass.output_rect);
            self.backend
                .SetRenderPassBackingDrawnRect(pass.RenderPassId(), pass.output_rect)
        }
        Ok(())
    }
    // Source: components/viz/service/display/direct_renderer.cc:876-897.
    fn CanSkipRenderPass(&self, pass: &AggregatedRenderPass, root: bool) -> bool {
        if root {
            return false;
        }
        if pass.cache_render_pass || self.allow_undamaged_nonroot_render_pass_to_skip {
            if pass.has_damage_from_contributing_content {
                return false;
            }
            return self
                .backend
                .IsRenderPassResourceAllocated(pass.RenderPassId());
        }
        false
    }
    // Source: components/viz/service/display/direct_renderer.cc:1204-1267.
    fn CalculateSizeForOutputSurface(&mut self, requested: Size) -> Size {
        let surface = self.reshape_size.unwrap_or_default();
        if requested == surface
            || !self.supports_viewporter
            || surface.width() == 0 && surface.height() == 0
            || self.settings.dont_round_texture_sizes_for_pixel_tests
        {
            self.device_viewport_size = requested;
            return requested;
        }
        if self.device_viewport_size == requested
            && self
                .last_viewport_resize_time
                .is_some_and(|time| time.elapsed() >= std::time::Duration::from_secs(1))
        {
            return requested;
        }
        let mut width = surface.width();
        let mut height = surface.height();
        const MULTIPLE: i32 = 256;
        if requested.width() > width {
            width = round_up(requested.width().saturating_add(MULTIPLE - 1), MULTIPLE);
        }
        if requested.height() > height {
            height = round_up(requested.height().saturating_add(MULTIPLE - 1), MULTIPLE);
        }
        if requested != self.device_viewport_size {
            self.last_viewport_resize_time = Some(std::time::Instant::now());
        }
        if width > self.max_texture_size {
            width = self.max_texture_size;
        }
        if height > self.max_texture_size {
            height = self.max_texture_size;
        }
        self.device_viewport_size = requested;
        Size::new(width, height)
    }
    // Source: components/viz/service/display/direct_renderer.cc:497-499.
    pub fn GetTargetDamageBoundingRect(&self) -> Rect {
        Rect::default()
    }
    // Source: components/viz/service/display/direct_renderer.cc:1274-1277.
    pub fn HasAllocatedResourcesForTesting(&self, id: RenderPassId) -> bool {
        self.backend.IsRenderPassResourceAllocated(id)
    }
    pub fn SetEnlargePassTextureAmountForTesting(&mut self, amount: Size) {
        self.enlarge_pass_texture_amount = amount
    }
}
fn round_up(value: i32, multiple: i32) -> i32 {
    // CheckedRoundUp's source checked arithmetic rejects overflow.
    value
        .checked_add(multiple - 1)
        .and_then(|v| (v / multiple).checked_mul(multiple))
        .expect("render pass dimension overflow")
}

// SOURCE_EXCLUDED: direct_renderer.cc:1-85: C++ includes, UMA enum and default
// value constructors; native Rust values/imports express ownership instead.
// SOURCE_EXCLUDED: direct_renderer.cc:112-121: target/device AxisTransform2d
// projection is supplied by SoftwareRenderer::BeginDrawingRenderPass canvas.
// SOURCE_EXCLUDED: direct_renderer.cc:153-156,240-260,299-356,377-390,397-409,
// 468-471,475-476: OutputSurface reshape, overlay/GPU/platform composition.
// SOURCE_EXCLUDED: direct_renderer.cc:218-231,704-738,1309-1311,1319-1331:
// delegated ink and Ozone overlay testing require external platform owners.
// SOURCE_EXCLUDED: direct_renderer.cc:235,293-298,362-369,933-938,944-946,
// 960-973,1287-1289,1298-1307: display color-space/HDR/output format policy;
// VizOutput and CPU RenderTarget carry no display-color-space capability.
// SOURCE_EXCLUDED: direct_renderer.cc:623-702: CopyOutputRequest geometry,
// readback, tracked element mapping. Canonical aggregate exposes no requests.
// SOURCE_EXCLUDED: direct_renderer.cc:1291-1296: gradient mask query belongs to
// GPU renderer callers; source SoftwareRenderer only applies rounded corners.
// SOURCE_EXCLUDED: direct_renderer.cc:1269-1272,1313-1317: raw pointer testing
// frame mutation and optional trace hooks; frame lifetime is statically borrowed.
// ADAPTED: direct_renderer.cc:210-217,422-448,480-489: multiple root planes are
// selected by VizOutput::RootDestination, canonical pass list stays borrowed,
// per-pass roots retain dependency order and frame destruction drops borrows.
// ADAPTED: direct_renderer.cc:899-958,975-990: host root planes use CPU backing
// resources, so renderer allocation applies to root as well as nonroot passes.
// Root scanout/color fields describe source requirements; CPU never scans out.
