// Source: components/viz/service/display/software_renderer.h:1-140
// Source: components/viz/service/display/software_renderer.cc:1-1119
//! SoftwareRenderer execution through the source-aligned `skia` Canvas.
//!
//! DirectRenderer continues to own traversal, pass allocation requirements and
//! damage. This backend owns only pass pixels and synchronous drawing. Missing
//! translated materials fail the frame; execution never retries with legacy
//! Skia after mutating a pass.
#![allow(non_snake_case)]

use crate::{render_target::RenderTarget, translated_adapter::*};
use gfx::geometry::{PointF, Rect, RectF, Size};
use paint_artifact::cc::paint::{filter_operation::FilterType, filter_operations::FilterOperations};
use viz_common::SkBlendMode as BlendMode;
use viz_common::draw_quad::{QuadMaterial, RenderPassId};
use renderer::{RenderPassRequirements, RenderUpdate, RendererBackend, RendererSettings};
use skia::{
    include::core::{
        SkClipOp::SkClipOp,
        SkPathTypes::SkPathFillType,
        SkSamplingOptions::{SkFilterMode, SkSamplingOptions},
        SkTileMode::SkTileMode,
    },
    raster_target::{N32BlitMode, PixelFormat, RasterTarget},
    src::{
        core::{
            SkBlendMode::SkBlendMode,
            SkCanvas::SrcRectConstraint,
            SkColor::{SkColor, SK_ColorBLUE, SK_ColorTRANSPARENT},
            SkM44::SkM44,
            SkMatrix::SkMatrix,
            SkPaint::{SkPaint, Style},
            SkPath::SkPath,
            SkPathBuilder::SkPathBuilder,
            SkPoint::SkPoint,
            SkRect::SkRect,
        },
        image::SkImage::SkImage,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};
use viz::{
    adapter::{AggregatedRenderPass, VizOutput},
    common::quads::aggregated_render_pass::{DrawQuad, SharedQuadState},
};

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
    fn ClearCanvas(&self, target: &mut RasterTarget<'_>) -> io::Result<()> {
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

/// Filter bounds consume only SkMatrix::mapVector. This adapter keeps the
/// translated SkMatrix concrete type inside the translated renderer while the
/// Paint contract carries only that semantic operation.
struct TranslatedFilterMapTransform<'a>(&'a SkMatrix);

impl paint_artifact::cc::paint::filter_operation::FilterMapTransform for TranslatedFilterMapTransform<'_> {
    fn MapVector(&self, x: f32, y: f32) -> (f32, f32) {
        let mapped = self.0.mapVector(SkPoint::make(x, y));
        (mapped.x(), mapped.y())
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

// SoftwareRenderer reads back a fresh bitmap even when a scrolling blur
// and its backdrop moved together. A render pass id alone cannot establish
// reuse: compare the actual N32 input and all local filter/clip parameters.
// The mask and destination clip are applied after this intermediate.
struct BlurredBackdrop {
    source: PassBacking,
    filters: FilterOperations,
    local: SkMatrix,
    bounds: Option<SkPath>,
    opacity: f32,
    clipped: PassBacking,
}

#[derive(Default)]
pub struct TranslatedSoftwareRenderer {
    render_pass_bitmaps: BTreeMap<RenderPassId, PassBacking>,
    backdrops: BTreeMap<RenderPassId, BlurredBackdrop>,
    video_bypass_passes: BTreeSet<RenderPassId>,
    settings: RendererSettings,
    update: RenderUpdate,
    current_pass: Option<RenderPassId>,
    current_rect: Rect,
    scissor_rect: Option<Rect>,
    profile_input: bool,
    n32_tile_blit: bool,
    framebuffer_damage: BTreeMap<RenderPassId, Rect>,
    drawn_damage: BTreeMap<RenderPassId, Rect>,
    pending_draws: Vec<PendingDraw>,
    pending_clear: Option<PendingClear>,
    frame_target: Option<RenderTarget>,
    direct_root_pass: Option<RenderPassId>,
    // The system text rendering settings PictureDrawQuad replay configures its
    // glyph strikes with (FontCache::AntialiasedTextEnabled / LcdTextEnabled).
    font_render_settings: raster::FontRenderSettings,
}

impl TranslatedSoftwareRenderer {
    /// The embedding supplies the same text rendering settings it gives the
    /// Page's RasterEngine, so Picture quads replay text as tiles do.
    pub fn WithFontRenderSettings(mut self, settings: raster::FontRenderSettings) -> Self {
        self.font_render_settings = settings;
        self
    }

    fn CanPartialSwap(&self) -> bool {
        true
    }

    fn BeginDrawingFrame(&mut self, input: &VizOutput) -> io::Result<()> {
        self.update = RenderUpdate::default();
        self.video_bypass_passes.clear();
        self.profile_input = browser_tracing::profile_input();
        self.n32_tile_blit = std::env::var_os("BROWSER_DISABLE_N32_TILE_BLIT").is_none();
        self.framebuffer_damage.clear();
        self.drawn_damage.clear();
        // SkiaRenderer bypasses a one-quad RenderPass and draws its content
        // with the consuming RPDQ transform. This is especially important for
        // video: Y and UV must be sampled at the final device resolution
        // before color conversion, rather than materialized into a 1x RGB
        // backing and scaled afterward.
        // Source: components/viz/service/display/skia_renderer.cc:1990-2239.
        for parent in input.Frame().RenderPasses() {
            if input.RootDestination(parent.RenderPassId()).is_none() {
                continue;
            }
            for quad in parent.Quads() {
                let QuadMaterial::CompositorRenderPass {
                    render_pass_id,
                    mask_resource_id,
                    ..
                } = &quad.material
                else {
                    continue;
                };
                if mask_resource_id.0 != 0 {
                    continue;
                }
                let Some(child) = input
                    .Frame()
                    .RenderPasses()
                    .iter()
                    .find(|pass| pass.RenderPassId() == *render_pass_id)
                else {
                    continue;
                };
                if Self::CanBypassVideoRenderPass(parent, quad, child) {
                    self.video_bypass_passes.insert(*render_pass_id);
                }
            }
        }
        Ok(())
    }

    fn CanBypassVideoRenderPass(
        parent: &AggregatedRenderPass,
        outer: &DrawQuad,
        child: &AggregatedRenderPass,
    ) -> bool {
        if !child.Filters().IsEmpty()
            || !child.BackdropFilters().IsEmpty()
            || child.Quads().len() != 1
            || outer.geometry.rect != child.OutputRect()
            || outer.geometry.visible_rect != child.OutputRect()
        {
            return false;
        }
        let texture = &child.Quads()[0];
        let QuadMaterial::Texture {
            tex_coord_rect,
            is_tex_coord_rect_normalized,
            nearest_neighbor,
            secure_output_only,
            is_video_frame,
            ..
        } = &texture.material
        else {
            return false;
        };
        if !*is_video_frame
            || !*is_tex_coord_rect_normalized
            || *nearest_neighbor
            || *secure_output_only
            || texture.geometry.rect != child.OutputRect()
            || texture.geometry.visible_rect != child.OutputRect()
            || tex_coord_rect.x() != 0.0
            || tex_coord_rect.y() != 0.0
            || tex_coord_rect.width() != 1.0
            || tex_coord_rect.height() != 1.0
        {
            return false;
        }
        let Some(inner_shared) = texture
            .geometry
            .shared_quad_state
            .and_then(|handle| child.TrySharedQuadState(handle))
        else {
            return false;
        };
        let Some(outer_shared) = outer
            .geometry
            .shared_quad_state
            .and_then(|handle| parent.TrySharedQuadState(handle))
        else {
            return false;
        };
        let inner = inner_shared.quad_to_target_transform.as_source();
        let outer_transform = outer_shared.quad_to_target_transform.as_source();
        let nearly = |a: f64, b: f64| (a - b).abs() <= 1.0 / 4096.0;
        inner_shared.opacity == 1.0
            && inner_shared.mask_filter_info.IsEmpty()
            && inner_shared.clip_rect.is_none()
            && nearly(inner.rc(0, 0), 1.0)
            && nearly(inner.rc(1, 1), 1.0)
            && nearly(inner.rc(0, 1), 0.0)
            && nearly(inner.rc(1, 0), 0.0)
            && nearly(inner.rc(0, 3), 0.0)
            && nearly(inner.rc(1, 3), 0.0)
            && outer_shared.opacity == 1.0
            && outer_shared.mask_filter_info.IsEmpty()
            && !inner.HasPerspective()
            && !outer_transform.HasPerspective()
            && nearly(outer_transform.rc(0, 1), 0.0)
            && nearly(outer_transform.rc(1, 0), 0.0)
            && outer_transform.rc(0, 0) > 0.0
            && outer_transform.rc(1, 1) > 0.0
    }

    fn FinishDrawingFrame(&mut self) -> io::Result<()> {
        if self.current_pass.is_some() || !self.pending_draws.is_empty() {
            return Err(io::Error::other(
                "translated renderer ended a frame with an unfinished render pass",
            ));
        }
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
            if !target.retained {
                self.framebuffer_damage.insert(id, full_bounds);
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
            backing.rect.set_x(pass.OutputRect().x());
            backing.rect.set_y(pass.OutputRect().y());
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

    fn clip_draw_region(target: &mut RasterTarget<'_>, region: &[PointF; 4], visible: Rect) {
        let mut path = SkPathBuilder::with_fill_type(SkPathFillType::kWinding);
        for (index, point) in region.iter().enumerate() {
            let x = point.x() - visible.x() as f32;
            let y = point.y() - visible.y() as f32;
            if index == 0 {
                path.moveToXY(x, y);
            } else {
                path.lineToXY(x, y);
            }
        }
        path.close();
        target.clip_path(&path.detach(None), SkClipOp::kIntersect, false);
    }

    fn TraceTargetPixel(target: &mut RasterTarget<'_>, x: i32, y: i32) -> io::Result<[u8; 4]> {
        let mut pixel = [0u32; 1];
        let info = image_info(
            1,
            1,
            viz_common::shared_image_format::SinglePlaneFormat::BGRA_8888,
        )?;
        if !target
            .read_pixels(
                &info,
                bytemuck::cast_slice_mut(pixel.as_mut_slice()),
                4,
                x,
                y,
            )
            .map_err(|error| raster_error("translated trace pixel readback failed", error))?
        {
            return Err(io::Error::other(
                "translated trace pixel readback returned false",
            ));
        }
        Ok(pixel[0].to_ne_bytes())
    }

    fn DrawQuadIntoTarget(
        &mut self,
        target: &mut RasterTarget<'_>,
        input: &VizOutput,
        pass: &AggregatedRenderPass,
        index: usize,
        draw_region: Option<&[PointF; 4]>,
    ) -> io::Result<()> {
        let quad_started = self.profile_input.then(std::time::Instant::now);
        let quad = pass
            .Quads()
            .get(index)
            .ok_or_else(|| io::Error::other("translated draw-quad index is invalid"))?;
        let shared = pass
            .TrySharedQuadState(
                quad.geometry
                    .shared_quad_state
                    .ok_or_else(|| io::Error::other("quad lacks SharedQuadState"))?,
            )
            .ok_or_else(|| io::Error::other("invalid SharedQuadState handle"))?;
        let material = match &quad.material {
            QuadMaterial::SolidColor { .. } => 0,
            QuadMaterial::Tile { .. } => 1,
            QuadMaterial::Texture { .. } => 2,
            QuadMaterial::DebugBorder { .. } => 3,
            QuadMaterial::CompositorRenderPass { .. } => 4,
            QuadMaterial::Picture { .. } => 5,
            QuadMaterial::SharedElement { .. } => 6,
            QuadMaterial::Surface { .. } => 7,
        };
        let mut trace = browser_tracing::span("renderer", "Renderer.Skia.DrawQuad");
        trace.set("material", material as f64);
        trace.set(
            "pixels",
            quad.geometry.visible_rect.width().max(0) as f64
                * quad.geometry.visible_rect.height().max(0) as f64,
        );
        trace.set(
            "root_pass",
            (self.direct_root_pass == Some(pass.RenderPassId())) as u8 as f64,
        );
        trace.set("layer_id", shared.layer_id as f64);
        trace.set("opacity", shared.opacity as f64);
        trace.set(
            "translate_x",
            shared.quad_to_target_transform.as_source().rc(0, 3),
        );
        trace.set(
            "translate_y",
            shared.quad_to_target_transform.as_source().rc(1, 3),
        );
        let current_rect = self.current_rect;
        let scissor = self.scissor_rect;
        let settings = self.settings.clone();
        let font_render_settings = self.font_render_settings;
        target.save();
        let draw_result = (|| -> io::Result<()> {
            if let Some(scissor) = scissor {
                target.clip_rect(&rect(scissor), SkClipOp::kIntersect, false);
            }
            target.set_matrix(&SkMatrix::Translate(
                -current_rect.x() as f32,
                -current_rect.y() as f32,
            ));
            if renderer::ShouldApplyRoundedCorner(quad, shared) {
                target.clip_rrect(
                    &rrect(&shared.mask_filter_info.rounded_corner_bounds),
                    SkClipOp::kIntersect,
                    true,
                );
            }
            // A perspective quad keeps its projective SkMatrix, as Chromium's
            // TransformToFlattenedSkMatrix does; a non-finite one draws
            // nothing (SkCanvas quickReject), so the quad is skipped.
            let Some(transform) =
                matrix(shared.quad_to_target_transform.as_source(), current_rect)
            else {
                return Ok(());
            };
            target.set_matrix(&transform);
            let antialias =
                if settings.force_antialiasing || !is_scale_and_integer_translate(&transform) {
                    let exterior = quad.geometry.rect == shared.quad_layer_rect;
                    settings.allow_antialiasing && (settings.force_antialiasing || exterior)
                } else {
                    false
                };
            let should_blend = quad.geometry.needs_blending
                || shared.opacity < 1.
                || !shared.mask_filter_info.IsEmpty()
                || shared.blend_mode != BlendMode::kSrcOver;
            let blend = if should_blend {
                blend_mode(shared.blend_mode)
            } else {
                SkBlendMode::kSrc
            };
            trace.set("antialias", antialias as u8 as f64);
            trace.set("blend", blend as u8 as f64);
            trace.set("scale_x", transform.rc(0, 0).into());
            trace.set("scale_y", transform.rc(1, 1).into());
            if let Some(region) = draw_region {
                Self::clip_draw_region(target, region, quad.geometry.visible_rect);
            }
            let material_result = (|| -> io::Result<()> {
                match &quad.material {
                    QuadMaterial::SolidColor { .. } => {
                        Self::DrawSolidColorQuad(target, quad, shared, blend, antialias)?;
                        self.update.solid_quads += 1;
                    }
                    QuadMaterial::Tile { .. } => {
                        self.DrawTileQuad(
                            target,
                            input,
                            quad,
                            shared,
                            blend,
                            antialias,
                            draw_region.is_none(),
                            draw_region,
                        )?;
                        self.update.tile_quads += 1;
                    }
                    QuadMaterial::Texture { .. } => {
                        self.DrawTextureQuad(
                            target,
                            input,
                            quad,
                            shared,
                            blend,
                            antialias,
                            draw_region.is_none(),
                        )?;
                        self.update.tile_quads += 1;
                    }
                    QuadMaterial::DebugBorder { .. } => {
                        Self::DrawDebugBorderQuad(target, quad, shared, blend)?;
                    }
                    QuadMaterial::CompositorRenderPass { .. } => {
                        self.DrawRenderPassQuad(target, input, quad, shared, blend, antialias)?;
                        self.update.render_pass_quads += 1;
                    }
                    QuadMaterial::Picture { .. } => {
                        Self::DrawPictureQuad(target, quad, shared, font_render_settings)?;
                        self.update.picture_quads += 1;
                    }
                    QuadMaterial::SharedElement { .. } => {
                        return Err(io::Error::other(
                            "unresolved SharedElement reached translated SoftwareRenderer",
                        ));
                    }
                    QuadMaterial::Surface { .. } => {
                        return Err(io::Error::other(
                            "unaggregated SurfaceDrawQuad reached translated SoftwareRenderer",
                        ));
                    }
                }
                Ok(())
            })();
            // Chromium's SoftwareRenderer::DoDrawQuad cannot fail: content the
            // software output cannot draw goes to DrawUnsupportedQuad
            // (software_renderer.cc:361-368, 440-444, 625-633). A quad whose
            // content the translated renderer reports as Unsupported takes the
            // same path instead of ending the window's Display; structural
            // invariant violations (Chromium's NOTREACHED) stay errors.
            match material_result {
                Err(error) if error.kind() == io::ErrorKind::Unsupported => {
                    eprintln!(
                        "rechrom-renderer-unsupported-quad {{\"material\":{material},\"message\":{:?}}}",
                        error.to_string()
                    );
                    Self::DrawUnsupportedQuad(target, quad, shared, blend, antialias)
                }
                result => result,
            }
        })();
        let restore_started = self.profile_input.then(std::time::Instant::now);
        let restore_result = target
            .restore()
            .map_err(|error| raster_error("translated draw-quad restore failed", error));
        if matches!(&quad.material, QuadMaterial::CompositorRenderPass { .. }) {
            if let Some(started) = restore_started {
                self.update.render_pass_restore_ns = self
                    .update
                    .render_pass_restore_ns
                    .saturating_add(started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
            }
        }
        draw_result.and(restore_result)?;

        if let Some(started) = quad_started {
            let elapsed = started.elapsed().as_nanos().min(u64::MAX as u128) as u64;
            let counter = match &quad.material {
                QuadMaterial::Tile { .. } | QuadMaterial::Texture { .. } => {
                    Some(&mut self.update.tile_ns)
                }
                QuadMaterial::Picture { .. } => Some(&mut self.update.picture_ns),
                QuadMaterial::SolidColor { .. } => Some(&mut self.update.solid_ns),
                QuadMaterial::CompositorRenderPass { .. } => Some(&mut self.update.render_pass_ns),
                _ => None,
            };
            if let Some(counter) = counter {
                *counter = counter.saturating_add(elapsed);
            }
        }
        self.update.quads += 1;
        self.update.damage_pixels = self.update.damage_pixels.saturating_add(
            quad.geometry.visible_rect.width().max(0) as usize
                * quad.geometry.visible_rect.height().max(0) as usize,
        );
        Ok(())
    }

    fn DrawSolidColorQuad(
        target: &mut RasterTarget<'_>,
        quad: &DrawQuad,
        shared: &SharedQuadState,
        blend: SkBlendMode,
        antialias: bool,
    ) -> io::Result<()> {
        let QuadMaterial::SolidColor { color: value, .. } = &quad.material else {
            return Ok(());
        };
        let mut paint = SkPaint::default();
        paint.setColor4f(&color(*value, shared.opacity), None);
        paint.setBlendMode(blend);
        paint.setAntiAlias(antialias);
        unsafe { target.draw_rect(&rect(quad.geometry.visible_rect), &paint) }
            .map_err(|error| raster_error("translated solid-color draw failed", error))
    }

    // Source: components/viz/service/display/software_renderer.cc:625-633
    // (release build: white; current_paint_ keeps DoDrawQuad's blend mode and
    // antialiasing).
    fn DrawUnsupportedQuad(
        target: &mut RasterTarget<'_>,
        quad: &DrawQuad,
        shared: &SharedQuadState,
        blend: SkBlendMode,
        antialias: bool,
    ) -> io::Result<()> {
        let mut paint = SkPaint::default();
        paint.setColor4f(
            &skia::src::core::SkColor::SkColor4f {
                fR: 1.,
                fG: 1.,
                fB: 1.,
                fA: 1.,
            },
            None,
        );
        paint.setAlpha((shared.opacity.clamp(0., 1.) * 255.) as u32);
        paint.setBlendMode(blend);
        paint.setAntiAlias(antialias);
        unsafe { target.draw_rect(&rect(quad.geometry.rect), &paint) }
            .map_err(|error| raster_error("translated unsupported-quad draw failed", error))
    }

    fn DrawDebugBorderQuad(
        target: &mut RasterTarget<'_>,
        quad: &DrawQuad,
        shared: &SharedQuadState,
        blend: SkBlendMode,
    ) -> io::Result<()> {
        let QuadMaterial::DebugBorder {
            color: value,
            width,
        } = &quad.material
        else {
            return Ok(());
        };
        let mut paint = SkPaint::default();
        paint.setColor4f(&color(*value, shared.opacity), None);
        paint.setBlendMode(blend);
        paint.setStyle(Style::kStroke_Style);
        paint.setStrokeWidth(*width as f32);
        paint.setAntiAlias(false);
        unsafe { target.draw_rect(&rect(quad.geometry.rect), &paint) }
            .map_err(|error| raster_error("translated debug-border draw failed", error))
    }

    fn DrawTileQuad(
        &mut self,
        target: &mut RasterTarget<'_>,
        input: &VizOutput,
        quad: &DrawQuad,
        shared: &SharedQuadState,
        blend: SkBlendMode,
        antialias: bool,
        has_rectangular_clip: bool,
        draw_region: Option<&[PointF; 4]>,
    ) -> io::Result<()> {
        let QuadMaterial::Tile {
            resource_id,
            tex_coord_rect,
            nearest_neighbor,
            ..
        } = &quad.material
        else {
            return Ok(());
        };
        let source = cc_base::math_util::MathUtil::ScaleRectProportional(
            *tex_coord_rect,
            RectF::from(quad.geometry.rect),
            RectF::from(quad.geometry.visible_rect),
        );
        // A one-to-one, pixel-aligned translation samples every source pixel at
        // its exact center. Linear and nearest filtering are therefore
        // identical, while the latter lets raster Skia use its copy/blend fast
        // path. Keep Chromium's requested filter for every scaled, rotated,
        // skewed or fractional mapping.
        let transform = shared.quad_to_target_transform.as_source();
        let nearly = |a: f64, b: f64| (a - b).abs() <= 1. / 4096.;
        let integral = |value: f64| (value - value.round()).abs() <= 1. / 4096.;
        // Sprite eligibility depends on the complete source-to-device matrix,
        // not on the source and CTM translations being integral separately.
        // Equal fractional source and device origins cancel: every destination
        // pixel center still lands exactly on a source pixel center. This is
        // the same condition SkTreatAsSprite evaluates after drawImageRect has
        // concatenated the subset matrix with the device CTM.
        let device_left = quad.geometry.visible_rect.x() as f64 + transform.rc(0, 3);
        let device_top = quad.geometry.visible_rect.y() as f64 + transform.rc(1, 3);
        let axis_aligned_one_to_one = nearly(
            source.width() as f64,
            quad.geometry.visible_rect.width() as f64,
        ) && nearly(
            source.height() as f64,
            quad.geometry.visible_rect.height() as f64,
        ) && !transform.HasPerspective()
            && nearly(transform.rc(0, 0), 1.)
            && nearly(transform.rc(1, 1), 1.)
            && nearly(transform.rc(0, 1), 0.)
            && nearly(transform.rc(1, 0), 0.);
        let pixel_aligned_one_to_one = axis_aligned_one_to_one
            && integral(device_left - source.x() as f64)
            && integral(device_top - source.y() as f64);
        let sampling = SkSamplingOptions::with_filter(if *nearest_neighbor {
            SkFilterMode::kNearest
        } else {
            SkFilterMode::kLinear
        });
        let fractional = |value: f32| (value - value.round()).abs() > 1. / 4096.;
        let fractional_source = fractional(source.x())
            || fractional(source.y())
            || fractional(source.right())
            || fractional(source.bottom());
        if self.profile_input {
            let source_width = source.width().max(0.);
            let source_height = source.height().max(0.);
            let target_scale_x = (transform.rc(0, 0).powi(2) + transform.rc(1, 0).powi(2)).sqrt();
            let target_scale_y = (transform.rc(0, 1).powi(2) + transform.rc(1, 1).powi(2)).sqrt();
            let target_width = quad.geometry.visible_rect.width().max(0) as f64 * target_scale_x;
            let target_height = quad.geometry.visible_rect.height().max(0) as f64 * target_scale_y;
            self.update.tile_source_pixels = self.update.tile_source_pixels.saturating_add(
                (f64::from(source_width) * f64::from(source_height))
                    .round()
                    .max(0.) as u64,
            );
            self.update.tile_target_pixels = self
                .update
                .tile_target_pixels
                .saturating_add((target_width * target_height).round().max(0.) as u64);
            self.update.tile_linear_quads += usize::from(!*nearest_neighbor);
            self.update.tile_fractional_source_quads += usize::from(fractional_source);
            self.update.tile_scaled_quads += usize::from(
                (f64::from(source_width) - target_width).abs() > 1. / 4096.
                    || (f64::from(source_height) - target_height).abs() > 1. / 4096.,
            );
            self.update.tile_blended_quads += usize::from(blend != SkBlendMode::kSrc);
            let integer_translation = |value: f64| (value - value.round()).abs() <= 1. / 4096.;
            self.update.tile_integer_translation_quads += usize::from(
                integer_translation(transform.rc(0, 3)) && integer_translation(transform.rc(1, 3)),
            );
        }
        // Keep the immutable read lease scoped to this draw. Chromium's
        // resource lifetime protocol releases it before cc attempts partial
        // raster into the same backing on a later frame.
        let lease = resource(input, *resource_id)?;
        let alpha = skia::src::core::SkFloatingPoint::sk_float_round2int(
            shared.opacity.clamp(0., 1.) * 255.,
        )
        .clamp(0, 255) as u8;
        let mask = &shared.mask_filter_info;
        let mut rounded_corner_regions = None;
        let blend_supported = matches!(
            blend,
            SkBlendMode::kSrc | SkBlendMode::kSrcOver | SkBlendMode::kDstIn
        );
        let blit_eligible = self.n32_tile_blit
            && pixel_aligned_one_to_one
            && has_rectangular_clip
            && !antialias
            && !mask.HasGradientMask()
            && blend_supported;
        let integral_source_subset = integral(source.x() as f64)
            && integral(source.y() as f64)
            && integral(source.right() as f64)
            && integral(source.bottom() as f64);
        // SkImageShader keeps linear filtering for a fractional translation,
        // even at 1:1 scale. Use the same clamp-bilerp semantics specialized
        // to the alpha-only software mask operation that otherwise dominates
        // the offscreen pass.
        let linear_dst_in_eligible = self.n32_tile_blit
            && blend == SkBlendMode::kDstIn
            && !*nearest_neighbor
            && axis_aligned_one_to_one
            && !pixel_aligned_one_to_one
            && integral_source_subset
            && (has_rectangular_clip || draw_region.is_some())
            && !antialias
            && mask.IsEmpty();
        let linear_src_over_eligible = self.n32_tile_blit
            && blend == SkBlendMode::kSrcOver
            && alpha == 255
            && !*nearest_neighbor
            && axis_aligned_one_to_one
            && !pixel_aligned_one_to_one
            && integral_source_subset
            && has_rectangular_clip
            && !antialias
            && mask.IsEmpty();
        let linear_n32_eligible = linear_dst_in_eligible || linear_src_over_eligible;
        let mut tile_trace = browser_tracing::span("renderer", "Renderer.Skia.TilePath");
        tile_trace.set("axis_one_to_one", axis_aligned_one_to_one as u8 as f64);
        tile_trace.set("scale_x", transform.rc(0, 0));
        tile_trace.set("skew_x", transform.rc(0, 1));
        tile_trace.set("skew_y", transform.rc(1, 0));
        tile_trace.set("scale_y", transform.rc(1, 1));
        tile_trace.set("blend", blend as u8 as f64);
        tile_trace.set("source_width", source.width().into());
        tile_trace.set("source_height", source.height().into());
        tile_trace.set("target_width", quad.geometry.visible_rect.width() as f64);
        tile_trace.set("target_height", quad.geometry.visible_rect.height() as f64);
        tile_trace.set("alignment_x", device_left - source.x() as f64);
        tile_trace.set("alignment_y", device_top - source.y() as f64);
        if !self.n32_tile_blit {
            self.update.tile_blit_disabled_quads += 1;
        } else if !pixel_aligned_one_to_one && !linear_n32_eligible {
            self.update.tile_blit_misaligned_quads += 1;
        } else if !has_rectangular_clip {
            self.update.tile_blit_complex_clip_quads += 1;
        } else if antialias {
            self.update.tile_blit_antialias_quads += 1;
        } else if mask.HasGradientMask() {
            self.update.tile_blit_gradient_mask_quads += 1;
        } else if !blend_supported {
            self.update.tile_blit_unsupported_blend_quads += 1;
        }
        if self.direct_root_pass == self.current_pass {
            if let Some((trace_x, trace_y)) = std::env::var("RECHROM_TRACE_COMPOSITOR_PIXEL")
                .ok()
                .and_then(|value| {
                    let (x, y) = value.split_once(',')?;
                    Some((x.parse::<i32>().ok()?, y.parse::<i32>().ok()?))
                })
            {
                let device_right = device_left + quad.geometry.visible_rect.width() as f64;
                let device_bottom = device_top + quad.geometry.visible_rect.height() as f64;
                if (trace_x as f64) >= device_left.floor()
                    && (trace_x as f64) < device_right.ceil()
                    && (trace_y as f64) >= device_top.floor()
                    && (trace_y as f64) < device_bottom.ceil()
                {
                    eprintln!(
                        "tile-blit-choice target=({trace_x},{trace_y}) resource={resource_id:?} eligible={blit_eligible} enabled={} aligned={pixel_aligned_one_to_one} rectangular_clip={has_rectangular_clip} antialias={antialias} gradient_mask={} blend={blend:?} source={source:?} visible={:?} transform={transform:?}",
                        self.n32_tile_blit,
                        mask.HasGradientMask(),
                        quad.geometry.visible_rect,
                    );
                }
            }
        }
        if linear_n32_eligible {
            self.update.tile_blit_eligible_quads += 1;
            let mapping = raster::execution::MapResourceForRead(lease.as_ref())?;
            let format = mapping.format();
            if format == viz_common::shared_image_format::SinglePlaneFormat::BGRA_8888
                || format == viz_common::shared_image_format::SinglePlaneFormat::BGRX_8888
            {
                // With AA disabled, Skia covers exactly the device pixels
                // whose centers lie inside the mapped destination rectangle.
                let target_left = device_left - self.current_rect.x() as f64;
                let target_top = device_top - self.current_rect.y() as f64;
                let target_right = target_left + quad.geometry.visible_rect.width() as f64;
                let target_bottom = target_top + quad.geometry.visible_rect.height() as f64;
                let mut destination = Rect::FromBounds(
                    (target_left - 0.5).ceil() as i32,
                    (target_top - 0.5).ceil() as i32,
                    (target_right - 0.5).ceil() as i32,
                    (target_bottom - 0.5).ceil() as i32,
                );
                destination.Intersect(Rect::FromXYWH(
                    0,
                    0,
                    self.current_rect.width(),
                    self.current_rect.height(),
                ));
                if let Some(scissor) = self.scissor_rect {
                    destination.Intersect(scissor);
                }
                if destination.IsEmpty() {
                    self.update.tile_blit_quads += 1;
                    return Ok(());
                }
                let mut spans = Vec::with_capacity(destination.height().max(0) as usize);
                if let Some(region) = draw_region {
                    let points = region.map(|point| {
                        (
                            point.x() as f64 - quad.geometry.visible_rect.x() as f64,
                            point.y() as f64 - quad.geometry.visible_rect.y() as f64,
                        )
                    });
                    let transform_x = transform.rc(0, 3);
                    let transform_y = transform.rc(1, 3);
                    for y in destination.y()..destination.bottom() {
                        // This is the non-AA pixel-center scan conversion of
                        // the same local polygon installed by
                        // SoftwareRenderer::DoDrawQuad.
                        let local_y = y as f64 + self.current_rect.y() as f64 + 0.5 - transform_y;
                        let mut intersections = [0.; 4];
                        let mut count = 0;
                        for edge in 0..4 {
                            let (x0, y0) = points[edge];
                            let (x1, y1) = points[(edge + 1) % 4];
                            if (y0 <= local_y && local_y < y1) || (y1 <= local_y && local_y < y0) {
                                intersections[count] = x0 + (local_y - y0) * (x1 - x0) / (y1 - y0);
                                count += 1;
                            }
                        }
                        if count < 2 {
                            continue;
                        }
                        let (mut left, mut right) = (intersections[0], intersections[0]);
                        for &x in &intersections[1..count] {
                            left = left.min(x);
                            right = right.max(x);
                        }
                        let start = ((transform_x + left - self.current_rect.x() as f64 - 0.5).ceil()
                            as i32)
                            .max(destination.x());
                        let end = ((transform_x + right - self.current_rect.x() as f64 - 0.5).ceil()
                            as i32)
                            .min(destination.right());
                        if start < end {
                            spans.push((start, y, end - start));
                        }
                    }
                } else {
                    spans.extend(
                        (destination.y()..destination.bottom())
                            .map(|y| (destination.x(), y, destination.width())),
                    );
                }
                if spans.is_empty() {
                    self.update.tile_blit_quads += 1;
                    return Ok(());
                }
                let source_translate_x = (self.current_rect.x() as f64 - device_left) as f32;
                let source_translate_y = (self.current_rect.y() as f64 - device_top) as f32;
                let blitted = if linear_dst_in_eligible {
                    target.blit_n32_linear_dst_in_spans(
                        mapping.bytes(),
                        mapping.size().width(),
                        mapping.size().height(),
                        mapping.row_bytes(),
                        source.x().round() as i32,
                        source.y().round() as i32,
                        source.width().round() as i32,
                        source.height().round() as i32,
                        source_translate_x,
                        source_translate_y,
                        &spans,
                        alpha,
                    )
                } else {
                    target.blit_n32_linear_src_over_spans(
                        mapping.bytes(),
                        mapping.size().width(),
                        mapping.size().height(),
                        mapping.row_bytes(),
                        source.x().round() as i32,
                        source.y().round() as i32,
                        source.width().round() as i32,
                        source.height().round() as i32,
                        source_translate_x,
                        source_translate_y,
                        &spans,
                        alpha,
                        lease.is_opaque(),
                    )
                };
                if blitted {
                    self.update.tile_blit_quads += 1;
                    return Ok(());
                }
                self.update.tile_blit_failed_quads += 1;
            } else {
                self.update.tile_blit_unsupported_format_quads += 1;
            }
        }
        if blit_eligible {
            self.update.tile_blit_eligible_quads += 1;
            let mapping = raster::execution::MapResourceForRead(lease.as_ref())?;
            let format = mapping.format();
            if let Some((trace_x, trace_y)) = std::env::var("RECHROM_TRACE_COMPOSITOR_PIXEL")
                .ok()
                .and_then(|value| {
                    let (x, y) = value.split_once(',')?;
                    Some((x.parse::<i32>().ok()?, y.parse::<i32>().ok()?))
                })
                .filter(|_| {
                    nearly(transform.rc(0, 0), 1.)
                        && nearly(transform.rc(1, 1), 1.)
                        && nearly(transform.rc(0, 1), 0.)
                        && nearly(transform.rc(1, 0), 0.)
                })
            {
                let local_x = trace_x - transform.rc(0, 3).round() as i32;
                let local_y = trace_y - transform.rc(1, 3).round() as i32;
                if local_x >= quad.geometry.visible_rect.x()
                    && local_x < quad.geometry.visible_rect.right()
                    && local_y >= quad.geometry.visible_rect.y()
                    && local_y < quad.geometry.visible_rect.bottom()
                {
                    let source_x = source.x().round() as i32
                        + local_x.saturating_sub(quad.geometry.visible_rect.x());
                    let source_y = source.y().round() as i32
                        + local_y.saturating_sub(quad.geometry.visible_rect.y());
                    if source_x >= 0
                        && source_x < mapping.size().width()
                        && source_y >= 0
                        && source_y < mapping.size().height()
                    {
                        let offset =
                            source_y as usize * mapping.row_bytes() + source_x as usize * 4;
                        let bytes = mapping.bytes();
                        if offset + 4 <= bytes.len() {
                            eprintln!(
                                "tile-source-pixel target=({trace_x},{trace_y}) resource={resource_id:?} source=({source_x},{source_y}) value={:?} format={format:?} size={:?} row_bytes={} source_rect={source:?}",
                                &bytes[offset..offset + 4],
                                mapping.size(),
                                mapping.row_bytes(),
                            );
                        }
                    }
                }
            }
            if format == viz_common::shared_image_format::SinglePlaneFormat::BGRA_8888
                || format == viz_common::shared_image_format::SinglePlaneFormat::BGRX_8888
            {
                let mode = match blend {
                    SkBlendMode::kSrc => N32BlitMode::Src,
                    SkBlendMode::kSrcOver => N32BlitMode::SrcOver,
                    SkBlendMode::kDstIn => N32BlitMode::DstIn,
                    _ => unreachable!("blend_supported admits only N32 fast-path modes"),
                };

                // Skia's sprite path can still use its row blitter under a
                // rounded clip. Decompose the rrect into three disjoint,
                // guaranteed-interior rectangles (top stem, full-width
                // middle, bottom stem), then leave only the small corner
                // pieces to Canvas. This preserves the exact rrect clip while
                // avoiding an image shader over the large interior.
                let visible = quad.geometry.visible_rect;
                let mut direct_regions = Vec::with_capacity(3);
                let mut corner_regions = Vec::with_capacity(4);
                if mask.IsEmpty() {
                    direct_regions.push(visible);
                } else if mask.HasRoundedCorners() {
                    // MaskFilterInfo is expressed in render-target space and
                    // is installed before the quad-to-target matrix. Sprite
                    // eligibility above guarantees this matrix is a pure 1:1
                    // translation, so move the mask bounds back into the
                    // quad's local space before intersecting tile geometry.
                    let target_bounds = mask.rounded_corner_bounds.rect;
                    let bounds = RectF::FromXYWH(
                        target_bounds.x() - transform.rc(0, 3) as f32,
                        target_bounds.y() - transform.rc(1, 3) as f32,
                        target_bounds.width(),
                        target_bounds.height(),
                    );
                    let radii = &mask.rounded_corner_bounds.corner_radii;
                    let left = (bounds.x() + radii[0].x().max(radii[3].x())).ceil() as i32;
                    let right = (bounds.right() - radii[1].x().max(radii[2].x())).floor() as i32;
                    let top = (bounds.y() + radii[0].y().max(radii[1].y())).ceil() as i32;
                    let bottom = (bounds.bottom() - radii[3].y().max(radii[2].y())).floor() as i32;
                    let bounds = Rect::FromBounds(
                        bounds.x().ceil() as i32,
                        bounds.y().ceil() as i32,
                        bounds.right().floor() as i32,
                        bounds.bottom().floor() as i32,
                    );
                    if left <= right && top <= bottom {
                        direct_regions.push(Rect::FromBounds(left, bounds.y(), right, top));
                        direct_regions.push(Rect::FromBounds(
                            bounds.x(),
                            top,
                            bounds.right(),
                            bottom,
                        ));
                        direct_regions.push(Rect::FromBounds(left, bottom, right, bounds.bottom()));
                        corner_regions.push(Rect::FromBounds(bounds.x(), bounds.y(), left, top));
                        corner_regions.push(Rect::FromBounds(right, bounds.y(), bounds.right(), top));
                        corner_regions.push(Rect::FromBounds(
                            bounds.x(),
                            bottom,
                            left,
                            bounds.bottom(),
                        ));
                        corner_regions.push(Rect::FromBounds(
                            right,
                            bottom,
                            bounds.right(),
                            bounds.bottom(),
                        ));
                    }
                } else {
                    let target_bounds = mask.rounded_corner_bounds.rect;
                    let bounds = RectF::FromXYWH(
                        target_bounds.x() - transform.rc(0, 3) as f32,
                        target_bounds.y() - transform.rc(1, 3) as f32,
                        target_bounds.width(),
                        target_bounds.height(),
                    );
                    direct_regions.push(Rect::FromBounds(
                        bounds.x().ceil() as i32,
                        bounds.y().ceil() as i32,
                        bounds.right().floor() as i32,
                        bounds.bottom().floor() as i32,
                    ));
                }

                for region in &mut direct_regions {
                    region.Intersect(visible);
                }
                direct_regions.retain(|region| !region.IsEmpty());
                let direct_region_count = direct_regions.len();
                let mut successful_regions = Vec::with_capacity(direct_region_count);
                for region in direct_regions {
                    let mut destination = Rect::FromXYWH(
                        region.x() + transform.rc(0, 3).round() as i32 - self.current_rect.x(),
                        region.y() + transform.rc(1, 3).round() as i32 - self.current_rect.y(),
                        region.width(),
                        region.height(),
                    );
                    let original_destination = destination;
                    destination.Intersect(Rect::FromXYWH(
                        0,
                        0,
                        self.current_rect.width(),
                        self.current_rect.height(),
                    ));
                    if let Some(scissor) = self.scissor_rect {
                        destination.Intersect(scissor);
                    }
                    if destination.IsEmpty() {
                        successful_regions.push(region);
                        continue;
                    }
                    let source_x = source.x().round() as i32
                        + region.x().saturating_sub(visible.x())
                        + destination.x().saturating_sub(original_destination.x());
                    let source_y = source.y().round() as i32
                        + region.y().saturating_sub(visible.y())
                        + destination.y().saturating_sub(original_destination.y());
                    if target.blit_n32(
                        mapping.bytes(),
                        mapping.size().width(),
                        mapping.size().height(),
                        mapping.row_bytes(),
                        source_x,
                        source_y,
                        destination.x(),
                        destination.y(),
                        destination.width(),
                        destination.height(),
                        mode,
                        alpha,
                        lease.is_opaque(),
                    ) {
                        successful_regions.push(region);
                    }
                }
                if !successful_regions.is_empty() {
                    let direct_complete = successful_regions.len() == direct_region_count;
                    self.update.tile_blit_quads += 1;
                    if mask.IsEmpty() {
                        return Ok(());
                    }
                    for region in successful_regions {
                        target.clip_rect(&rect(region), SkClipOp::kDifference, false);
                    }
                    if direct_complete && direct_region_count > 0 && corner_regions.len() == 4 {
                        rounded_corner_regions = Some(corner_regions);
                    }
                } else {
                    self.update.tile_blit_failed_quads += 1;
                }
            } else {
                self.update.tile_blit_unsupported_format_quads += 1;
            }
        }
        let image_started = self.profile_input.then(std::time::Instant::now);
        let image = lease_image(lease)?;
        if let Some(started) = image_started {
            self.update.tile_image_ns = self
                .update
                .tile_image_ns
                .saturating_add(started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
        }
        let mut paint = SkPaint::default();
        paint.setAlphaf(alpha as f32 / 255.);
        paint.setBlendMode(blend);
        paint.setAntiAlias(antialias);
        let draw_started = self.profile_input.then(std::time::Instant::now);
        let result = if let Some(corner_regions) = rounded_corner_regions {
            let mut result = Ok(());
            for mut region in corner_regions {
                region.Intersect(quad.geometry.visible_rect);
                if region.IsEmpty() {
                    continue;
                }
                let source_region = RectF::FromXYWH(
                    source.x() + (region.x() - quad.geometry.visible_rect.x()) as f32,
                    source.y() + (region.y() - quad.geometry.visible_rect.y()) as f32,
                    region.width() as f32,
                    region.height() as f32,
                );
                target.save();
                target.clip_rect(&rect(region), SkClipOp::kIntersect, false);
                let draw_result = unsafe {
                    target.draw_image_rect(
                        &image,
                        Some(&rectf(source_region)),
                        &rect(region),
                        &sampling,
                        Some(&paint),
                        SrcRectConstraint::kStrict_SrcRectConstraint,
                    )
                }
                .map_err(|error| raster_error("translated rounded tile draw failed", error));
                let restore_result = target
                    .restore()
                    .map_err(|error| raster_error("translated rounded tile restore failed", error));
                result = result.and(draw_result).and(restore_result);
            }
            result
        } else {
            unsafe {
                target.draw_image_rect(
                    &image,
                    Some(&rectf(source)),
                    &rect(quad.geometry.visible_rect),
                    &sampling,
                    Some(&paint),
                    SrcRectConstraint::kStrict_SrcRectConstraint,
                )
            }
            .map_err(|error| raster_error("translated tile draw failed", error))
        };
        if let Some(started) = draw_started {
            self.update.tile_draw_ns = self
                .update
                .tile_draw_ns
                .saturating_add(started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
        }
        result
    }

    // Source: components/viz/service/display/software_renderer.cc and
    // texture_draw_quad.h. Single-plane textures share SoftwareRenderer's
    // image draw. Multiplanar video leases are kept as Texture (never Tile)
    // and enter the dedicated YUVA mapping path beside lease_image.
    fn DrawTextureQuad(
        &mut self,
        target: &mut RasterTarget<'_>,
        input: &VizOutput,
        quad: &DrawQuad,
        shared: &SharedQuadState,
        blend: SkBlendMode,
        antialias: bool,
        has_rectangular_clip: bool,
    ) -> io::Result<()> {
        let QuadMaterial::Texture {
            resource_id,
            tex_coord_rect,
            is_tex_coord_rect_normalized,
            nearest_neighbor,
            secure_output_only,
            is_video_frame,
            ..
        } = &quad.material
        else {
            return Ok(());
        };
        if *secure_output_only {
            return Err(io::Error::other(
                "secure TextureDrawQuad cannot use the software output",
            ));
        }
        let lease = resource(input, *resource_id)?;
        let size = lease.size();
        if size.width() <= 0 || size.height() <= 0 {
            return Err(io::Error::other("TextureDrawQuad resource is empty"));
        }
        if lease.format().is_multi_plane() {
            if !*is_video_frame {
                return Err(io::Error::other(
                    "multiplanar TextureDrawQuad must identify a video frame",
                ));
            }
            let source = if *is_tex_coord_rect_normalized {
                RectF::FromXYWH(
                    tex_coord_rect.x() * size.width() as f32,
                    tex_coord_rect.y() * size.height() as f32,
                    tex_coord_rect.width() * size.width() as f32,
                    tex_coord_rect.height() * size.height() as f32,
                )
            } else {
                *tex_coord_rect
            };
            let source = cc_base::math_util::MathUtil::ScaleRectProportional(
                source,
                RectF::from(quad.geometry.rect),
                RectF::from(quad.geometry.visible_rect),
            );
            let image = video_lease_image(lease)?;
            let sampling = SkSamplingOptions::with_filter(if *nearest_neighbor {
                SkFilterMode::kNearest
            } else {
                SkFilterMode::kLinear
            });
            let mut paint = SkPaint::default();
            paint.setAlphaf(shared.opacity.clamp(0., 1.));
            paint.setBlendMode(blend);
            paint.setAntiAlias(antialias);
            return unsafe {
                target.draw_image_rect(
                    &image,
                    Some(&rectf(source)),
                    &rect(quad.geometry.visible_rect),
                    &sampling,
                    Some(&paint),
                    SrcRectConstraint::kStrict_SrcRectConstraint,
                )
            }
            .map_err(|error| raster_error("translated video texture draw failed", error));
        }
        let mut tile = quad.clone();
        tile.material = QuadMaterial::Tile {
            resource_id: *resource_id,
            tex_coord_rect: if *is_tex_coord_rect_normalized {
                RectF::FromXYWH(
                    tex_coord_rect.x() * size.width() as f32,
                    tex_coord_rect.y() * size.height() as f32,
                    tex_coord_rect.width() * size.width() as f32,
                    tex_coord_rect.height() * size.height() as f32,
                )
            } else {
                *tex_coord_rect
            },
            nearest_neighbor: *nearest_neighbor,
            force_anti_aliasing_off: false,
        };
        drop(lease);
        self.DrawTileQuad(
            target,
            input,
            &tile,
            shared,
            blend,
            antialias,
            has_rectangular_clip,
            None,
        )
    }

    // Source: components/viz/service/display/software_renderer.cc:393-431.
    // Picture geometry belongs to SoftwareRenderer; PaintOp execution remains
    // in raster's translated replay adapter and uses this exact live pass
    // target. No tile allocation or RasterEngine resource is introduced here.
    fn DrawPictureQuad(
        target: &mut RasterTarget<'_>,
        quad: &DrawQuad,
        shared: &SharedQuadState,
        font_render_settings: raster::FontRenderSettings,
    ) -> io::Result<()> {
        let QuadMaterial::Picture {
            content_rect,
            tex_coord_rect,
            contents_scale,
            nearest_neighbor,
            image_animation_map,
            display_item_list,
            raster_inducing_scroll_offsets,
        } = &quad.material
        else {
            return Ok(());
        };
        if !image_animation_map.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "animated Picture replay requires the native PaintImage frame resolver",
            ));
        }
        let content = if tex_coord_rect.IsEmpty() {
            SkMatrix::I().clone()
        } else {
            let sx = quad.geometry.rect.width() as f32 / tex_coord_rect.width();
            let sy = quad.geometry.rect.height() as f32 / tex_coord_rect.height();
            SkMatrix::MakeAll(
                sx,
                0.,
                quad.geometry.rect.x() as f32 - tex_coord_rect.x() * sx,
                0.,
                sy,
                quad.geometry.rect.y() as f32 - tex_coord_rect.y() * sy,
                0.,
                0.,
                1.,
            )
        };
        target.save();
        let draw_result = (|| -> io::Result<()> {
            target.concat(&content);
            target.translate(-content_rect.x() as f32, -content_rect.y() as f32);
            target.clip_rect(&rect(*content_rect), SkClipOp::kIntersect, false);
            target.scale(*contents_scale, *contents_scale);
            raster::execution::ReplayDisplayItemListIntoTranslatedTarget(
                display_item_list
                    .as_deref()
                    .ok_or_else(|| io::Error::other("Picture quad lacks display list"))?,
                *nearest_neighbor,
                raster_inducing_scroll_offsets,
                shared.opacity,
                target,
                font_render_settings,
            )
        })();
        let restore_result = target
            .restore()
            .map_err(|error| raster_error("translated Picture geometry restore failed", error));
        draw_result.and(restore_result)
    }

    fn DrawRenderPassQuad(
        &mut self,
        target: &mut RasterTarget<'_>,
        input: &VizOutput,
        quad: &DrawQuad,
        shared: &SharedQuadState,
        blend: SkBlendMode,
        antialias: bool,
    ) -> io::Result<()> {
        let setup_started = self.profile_input.then(std::time::Instant::now);
        let QuadMaterial::CompositorRenderPass {
            render_pass_id,
            mask_resource_id,
            mask_uv_rect,
            mask_texture_size,
            filters_scale,
            filters_origin,
            ..
        } = &quad.material
        else {
            return Ok(());
        };
        let child = input
            .Frame()
            .RenderPasses()
            .iter()
            .find(|pass| pass.RenderPassId() == *render_pass_id)
            .ok_or_else(|| io::Error::other("referenced aggregate pass is absent"))?;
        if self.video_bypass_passes.contains(render_pass_id) {
            return self.DrawBypassedVideoRenderPass(target, input, quad, child, shared, blend);
        }
        self.update.render_pass_pixels = self.update.render_pass_pixels.saturating_add(
            quad.geometry.visible_rect.width().max(0) as u64
                * quad.geometry.visible_rect.height().max(0) as u64,
        );
        self.update.transparent_render_pass_quads += child.has_transparent_background as usize;
        let local = SkMatrix::MakeAll(
            filters_scale.x(),
            0.,
            filters_origin.x() * filters_scale.x(),
            0.,
            filters_scale.y(),
            filters_origin.y() * filters_scale.y(),
            0.,
            0.,
            1.,
        );
        let backing = self.render_pass_bitmaps.get(render_pass_id);
        let filter_image = if child.Filters().IsEmpty() {
            None
        } else {
            Self::ApplyImageFilter(child.Filters(), backing, &local, quad.geometry.rect)?
        };
        if !child.Filters().IsEmpty() && filter_image.is_none() {
            return Ok(());
        }
        let (dest, visible, source_size) = if let Some((_, dest)) = &filter_image {
            (*dest, *dest, dest.size())
        } else if let Some(backing) = backing {
            if backing.drawn_rect.IsEmpty() {
                return Ok(());
            }
            let dest = if quad.geometry.rect.IsEmpty() {
                backing.drawn_rect
            } else {
                quad.geometry.rect
            };
            // SoftwareRenderer's content_rect covers the pixels actually
            // drawn by the child pass; dest_rect remains the
            // RenderPassDrawQuad rect. They differ for a stretched
            // SurfaceDrawQuad (including device-scale mapping), and the
            // reusable backing may be larger than the drawn pass. Sampling
            // either destination size or backing allocation size includes
            // transparent padding and leaves DPR>1 output partially blank.
            // Source: components/viz/service/display/software_renderer.cc:
            //         537-577.
            (dest, quad.geometry.visible_rect, backing.drawn_rect.size())
        } else {
            return Ok(());
        };
        let source = SkRect::MakeLTRB(
            0.,
            0.,
            source_size.width() as f32,
            source_size.height() as f32,
        );
        // AggregatedRenderPassDrawQuad has no nearest-neighbor override.
        // Chromium's production SkiaRenderer therefore resolves it through
        // GetSampling() to bilinear, including integer device-scale mapping.
        // Keeping SoftwareRenderer's default-nearest state here first
        // rasterized a delegated video Surface at 1x and then duplicated its
        // edge texels at DPR>1.
        // Source: components/viz/service/display/skia_renderer.cc:302-324.
        let sampling = SkSamplingOptions::with_filter(SkFilterMode::kLinear);
        let mask = if mask_resource_id.0 == 0 {
            None
        } else {
            Some(resource(input, *mask_resource_id)?)
        };
        let mask_image = mask.map(lease_image).transpose()?;
        let mask_source = SkRect::MakeLTRB(
            mask_uv_rect.x() * mask_texture_size.width() as f32,
            mask_uv_rect.y() * mask_texture_size.height() as f32,
            mask_uv_rect.right() * mask_texture_size.width() as f32,
            mask_uv_rect.bottom() * mask_texture_size.height() as f32,
        );
        let opacity = (shared.opacity * 255.) as u8 as f32 / 255.;
        if Self::ShouldApplyBackdropFilters(child.BackdropFilters(), shared.opacity) {
            debug_assert!(
                child.Filters().IsEmpty(),
                "Filters should always be in a separate Effect node"
            );
            target.save();
            target.clip_rect(&rect(visible), SkClipOp::kIntersect, false);
            let backdrop_mask = mask_image.as_ref().map(|image| {
                (
                    Arc::clone(image),
                    mask_source.clone(),
                    dest,
                    sampling.clone(),
                )
            });
            let draw_result = Self::DrawBackdropFilter(
                &mut self.backdrops,
                *render_pass_id,
                target,
                &mut self.update,
                child.BackdropFilters(),
                child.BackdropFilterBounds(),
                &local,
                quad.geometry.visible_rect,
                shared.opacity,
                self.current_rect.size(),
                backdrop_mask,
            );
            let restore_result = target
                .restore()
                .map_err(|error| raster_error("translated backdrop outer restore failed", error));
            draw_result.and(restore_result)?;
        }

        // Source: components/viz/service/display/software_renderer.cc
        // (DrawRenderPassQuad). Chromium draws the pass as
        // drawRect(dest_visible_rect) with the pass bitmap's image shader; for
        // an unfiltered, pixel-aligned, fully opaque (alpha 255) paint the
        // legacy ARGB32 shader blitter reduces to the same N32 source-over /
        // source row copy as this direct blit. A translucent paint is not
        // equivalent: the shader context first scales each source pixel by
        // SkAlpha255To256(paint alpha) and then blends it with
        // S32A_Opaque, which rounds differently from a global-alpha row
        // blend. Those quads take the shader path below.
        let transform = shared.quad_to_target_transform.as_source();
        let nearly = |a: f64, b: f64| (a - b).abs() <= 1. / 4096.;
        let integral = |value: f64| (value - value.round()).abs() <= 1. / 4096.;
        let direct_pass_blit = opacity >= 1.
            && child.Filters().IsEmpty()
            && mask_image.is_none()
            && shared.mask_filter_info.IsEmpty()
            && !antialias
            && matches!(blend, SkBlendMode::kSrc | SkBlendMode::kSrcOver)
            && !transform.HasPerspective()
            && nearly(transform.rc(0, 0), 1.)
            && nearly(transform.rc(1, 1), 1.)
            && nearly(transform.rc(0, 1), 0.)
            && nearly(transform.rc(1, 0), 0.)
            && integral(transform.rc(0, 3))
            && integral(transform.rc(1, 3))
            && dest.width() == source_size.width()
            && dest.height() == source_size.height();
        if direct_pass_blit {
            if let Some(backing) = backing {
                let mut region = visible;
                let mut destination = Rect::FromXYWH(
                    region.x() + transform.rc(0, 3).round() as i32 - self.current_rect.x(),
                    region.y() + transform.rc(1, 3).round() as i32 - self.current_rect.y(),
                    region.width(),
                    region.height(),
                );
                let original_destination = destination;
                destination.Intersect(Rect::FromXYWH(
                    0,
                    0,
                    self.current_rect.width(),
                    self.current_rect.height(),
                ));
                if let Some(scissor) = self.scissor_rect {
                    destination.Intersect(scissor);
                }
                if destination.IsEmpty() {
                    return Ok(());
                }
                region.set_x(region.x() + (destination.x() - original_destination.x()));
                region.set_y(region.y() + (destination.y() - original_destination.y()));
                region.set_width(destination.width());
                region.set_height(destination.height());
                let source_x = region.x().saturating_sub(dest.x());
                let source_y = region.y().saturating_sub(dest.y());
                let mode = if blend == SkBlendMode::kSrc {
                    N32BlitMode::Src
                } else {
                    N32BlitMode::SrcOver
                };
                if let Some(started) = setup_started {
                    self.update.render_pass_setup_ns = self
                        .update
                        .render_pass_setup_ns
                        .saturating_add(started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
                }
                let blit_started = self.profile_input.then(std::time::Instant::now);
                if target.blit_n32(
                    bytemuck::cast_slice(backing.pixels.as_slice()),
                    backing.rect.width(),
                    backing.rect.height(),
                    backing.rect.width() as usize * 4,
                    source_x,
                    source_y,
                    destination.x(),
                    destination.y(),
                    destination.width(),
                    destination.height(),
                    mode,
                    (opacity * 255.).round().clamp(0., 255.) as u8,
                    !child.has_transparent_background,
                ) {
                    if let Some(started) = blit_started {
                        self.update.render_pass_blit_ns =
                            self.update.render_pass_blit_ns.saturating_add(
                                started.elapsed().as_nanos().min(u64::MAX as u128) as u64,
                            );
                    }
                    self.update.render_pass_blit_quads += 1;
                    return Ok(());
                }
            }
        }
        // RasterFromPixmapCopy owns an immutable copy of the pass. Construct
        // it only for the SkCanvas fallback: the direct N32 path above reads
        // the live pass backing synchronously and needs no snapshot.
        let image = if let Some((filtered, _)) = &filter_image {
            filtered.image()?
        } else if let Some(backing) = backing {
            backing.image()?
        } else {
            return Ok(());
        };
        target.save();
        target.clip_rect(&rect(visible), SkClipOp::kIntersect, false);
        let draw_result = (|| -> io::Result<()> {
            if mask_image.is_some() {
                let mut layer = SkPaint::default();
                layer.setAlphaf(opacity);
                layer.setBlendMode(blend);
                target
                    .save_layer(None, Some(&layer))
                    .map_err(|error| raster_error("translated child mask layer failed", error))?;
            }
            let mut content = SkPaint::default();
            content.setAlphaf(if mask_image.is_some() { 1. } else { opacity });
            content.setBlendMode(if mask_image.is_some() {
                SkBlendMode::kSrcOver
            } else {
                blend
            });
            content.setAntiAlias(antialias);
            // Source: software_renderer.cc DrawRenderPassQuad:
            //   SkMatrix content_mat = SkMatrix::RectToRect(content_rect, dest_rect);
            //   shader = source_bitmap->makeShader(current_sampling_, content_mat);
            //   current_paint_.setShader(std::move(shader));
            //   current_canvas_->drawRect(dest_visible_rect, current_paint_);
            // The paint alpha therefore reaches the image shader context
            // (SkBitmapProcState's alpha scale) instead of a drawImageRect
            // sprite's global-alpha row blend. `source` starts at the origin,
            // so RectToRect(kFill) is a scale plus the destination origin.
            let content_mat = SkMatrix::MakeAll(
                dest.width() as f32 / source.width(),
                0.,
                dest.x() as f32,
                0.,
                dest.height() as f32 / source.height(),
                dest.y() as f32,
                0.,
                0.,
                1.,
            );
            let shader = image
                .makeShaderWithMatrix(SkTileMode::kClamp, SkTileMode::kClamp, &sampling, &content_mat)
                .ok_or_else(|| io::Error::other("translated child-pass image shader failed"))?;
            content.setShader(Some(shader));
            unsafe { target.draw_rect(&rect(visible), &content) }
                .map_err(|error| raster_error("translated child-pass draw failed", error))?;
            if let Some(mask_image) = &mask_image {
                let mut mask_paint = SkPaint::default();
                mask_paint.setAlphaf(1.);
                mask_paint.setBlendMode(SkBlendMode::kDstIn);
                mask_paint.setAntiAlias(false);
                unsafe {
                    target.draw_image_rect(
                        mask_image,
                        Some(&mask_source),
                        &rect(dest),
                        &sampling,
                        Some(&mask_paint),
                        SrcRectConstraint::kFast_SrcRectConstraint,
                    )
                }
                .map_err(|error| raster_error("translated child-pass mask draw failed", error))?;
                target.restore().map_err(|error| {
                    raster_error("translated child-pass mask layer restore failed", error)
                })?;
            }
            Ok(())
        })();
        let restore_result = target
            .restore()
            .map_err(|error| raster_error("translated child-pass restore failed", error));
        draw_result.and(restore_result)
    }

    fn DrawBypassedVideoRenderPass(
        &mut self,
        target: &mut RasterTarget<'_>,
        input: &VizOutput,
        outer: &DrawQuad,
        child: &AggregatedRenderPass,
        shared: &SharedQuadState,
        blend: SkBlendMode,
    ) -> io::Result<()> {
        let texture = child
            .Quads()
            .first()
            .ok_or_else(|| io::Error::other("bypassed video pass lost its texture quad"))?;
        let QuadMaterial::Texture { resource_id, .. } = &texture.material else {
            return Err(io::Error::other(
                "bypassed video pass no longer contains a TextureDrawQuad",
            ));
        };
        let transform = shared.quad_to_target_transform.as_source();
        let output_width = (outer.geometry.rect.width() as f64 * transform.rc(0, 0))
            .round()
            .clamp(1.0, i32::MAX as f64) as i32;
        let output_height = (outer.geometry.rect.height() as f64 * transform.rc(1, 1))
            .round()
            .clamp(1.0, i32::MAX as f64) as i32;
        let lease = resource(input, *resource_id)?;
        let image_started = self.profile_input.then(std::time::Instant::now);
        let image = video_lease_image_scaled(lease, output_width, output_height)?;
        if let Some(started) = image_started {
            self.update.tile_image_ns = self
                .update
                .tile_image_ns
                .saturating_add(started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
        }
        let source = SkRect::MakeLTRB(0.0, 0.0, output_width as f32, output_height as f32);
        let sampling = SkSamplingOptions::with_filter(SkFilterMode::kNearest);
        let mut paint = SkPaint::default();
        paint.setAlphaf(shared.opacity.clamp(0.0, 1.0));
        paint.setBlendMode(blend);
        paint.setAntiAlias(false);
        target.save();
        target.clip_rect(
            &rect(outer.geometry.visible_rect),
            SkClipOp::kIntersect,
            false,
        );
        let draw_result = unsafe {
            target.draw_image_rect(
                &image,
                Some(&source),
                &rect(outer.geometry.rect),
                &sampling,
                Some(&paint),
                SrcRectConstraint::kStrict_SrcRectConstraint,
            )
        }
        .map_err(|error| raster_error("translated bypassed video draw failed", error));
        let restore_result = target
            .restore()
            .map_err(|error| raster_error("translated bypassed video restore failed", error));
        self.update.tile_quads += 1;
        draw_result.and(restore_result)
    }

    /// Source: components/viz/service/display/software_renderer.cc:799-840.
    /// Foreground filters render into their expanded forward bounds before
    /// opacity, masks and the render-pass blend are applied by the parent.
    fn ApplyImageFilter(
        filters: &paint_artifact::cc::paint::filter_operations::FilterOperations,
        source: Option<&PassBacking>,
        local: &SkMatrix,
        quad: Rect,
    ) -> io::Result<Option<(PassBacking, Rect)>> {
        let transform = TranslatedFilterMapTransform(local);
        let bound = filters.MapRect(
            gfx::Rect::new(
                gfx::Point::new(quad.x(), quad.y()),
                gfx::Size::new(quad.width(), quad.height()),
            ),
            Some(&transform),
        );
        let bounds = Rect::FromXYWH(bound.x(), bound.y(), bound.width(), bound.height());
        if bounds.IsEmpty() {
            return Ok(None);
        }
        let mut bitmap = PassBacking::new(Rect::FromXYWH(0, 0, bounds.width(), bounds.height()))?;
        let mut target = RasterTarget::new(
            bytemuck::cast_slice_mut(bitmap.pixels.as_mut_slice()),
            bounds.width(),
            bounds.height(),
            bounds.width() as usize * 4,
            PixelFormat::Bgra8888,
            None,
        )
        .map_err(|error| raster_error("translated filter target creation failed", error))?;
        let offset = SkMatrix::Translate(-bounds.x() as f32, -bounds.y() as f32);
        let mut filter_matrix = offset.clone();
        filter_matrix.preConcat(local);
        let filter = raster::execution::BuildTranslatedFilterOperations(
            filters,
            &SkM44::from(&filter_matrix),
        )?;
        let mut paint = SkPaint::default();
        paint.setImageFilter(filter);
        paint.setBlendMode(SkBlendMode::kSrcOver);
        target.set_matrix(&offset);
        if let Some(source) = source {
            let image = source.image()?;
            let source_rect =
                SkRect::MakeLTRB(0., 0., source.rect.width() as f32, source.rect.height() as f32);
            let destination = Rect::FromXYWH(quad.x(), quad.y(), source.rect.width(), source.rect.height());
            let sampling = SkSamplingOptions::with_filter(SkFilterMode::kNearest);
            unsafe {
                target.draw_image_rect(
                    &image,
                    Some(&source_rect),
                    &rect(destination),
                    &sampling,
                    Some(&paint),
                    SrcRectConstraint::kFast_SrcRectConstraint,
                )
            }
            .map_err(|error| raster_error("translated image-filter source draw failed", error))?;
        } else {
            paint.setColor4f(
                &skia::src::core::SkColor::SkColor4f {
                    fR: 0.,
                    fG: 0.,
                    fB: 0.,
                    fA: 1.,
                },
                None,
            );
            unsafe { target.draw_rect(&rect(bounds), &paint) }
                .map_err(|error| raster_error("translated image-filter fill failed", error))?;
        }
        target
            .finish()
            .map_err(|error| raster_error("translated image-filter target finish failed", error))?;
        bitmap.drawn_rect = Rect::FromXYWH(0, 0, bounds.width(), bounds.height());
        Ok(Some((bitmap, bounds)))
    }

    fn ShouldApplyBackdropFilters(
        filters: &paint_artifact::cc::paint::filter_operations::FilterOperations,
        opacity: f32,
    ) -> bool {
        !filters.IsEmpty() && opacity != 0.
    }

    /// Source: components/viz/service/display/software_renderer.cc:842-872.
    fn ApplyBackdropFilterWithExactOutputSize(
        filters: &paint_artifact::cc::paint::filter_operations::FilterOperations,
        source: &PassBacking,
        local: &SkMatrix,
        output: Rect,
        update: &mut RenderUpdate,
    ) -> io::Result<PassBacking> {
        let mut trace = browser_tracing::span("renderer", "Renderer.BackdropFilter");
        trace.set("width", output.width() as f64);
        trace.set("height", output.height() as f64);
        let transform = TranslatedFilterMapTransform(local);
        let input = filters.MapRectReverse(
            gfx::Rect::new(
                gfx::Point::new(output.x(), output.y()),
                gfx::Size::new(output.width(), output.height()),
            ),
            Some(&transform),
        );
        let reverse = Rect::FromXYWH(input.x(), input.y(), input.width(), input.height());
        let needs_mirror = !output.Contains(reverse);
        let crop = if needs_mirror {
            let mut crop = PassBacking::new(Rect::FromXYWH(0, 0, output.width(), output.height()))?;
            let mut target = RasterTarget::new(
                bytemuck::cast_slice_mut(crop.pixels.as_mut_slice()),
                output.width(),
                output.height(),
                output.width() as usize * 4,
                PixelFormat::Bgra8888,
                None,
            )
            .map_err(|error| raster_error("translated backdrop crop allocation failed", error))?;
            let image = source.image()?;
            let source_rect =
                SkRect::MakeLTRB(0., 0., source.rect.width() as f32, source.rect.height() as f32);
            let mut paint = SkPaint::default();
            paint.setBlendMode(SkBlendMode::kSrc);
            unsafe {
                target.draw_image_rect(
                    &image,
                    Some(&source_rect),
                    &source_rect,
                    &SkSamplingOptions::with_filter(SkFilterMode::kNearest),
                    Some(&paint),
                    SrcRectConstraint::kFast_SrcRectConstraint,
                )
            }
            .map_err(|error| raster_error("translated backdrop crop draw failed", error))?;
            target
                .finish()
                .map_err(|error| raster_error("translated backdrop crop finish failed", error))?;
            crop.drawn_rect = crop.rect;
            Some(crop)
        } else {
            None
        };

        let alloc_started = std::time::Instant::now();
        let mut result = PassBacking::new(Rect::FromXYWH(0, 0, output.width(), output.height()))?;
        let mut target = RasterTarget::new(
            bytemuck::cast_slice_mut(result.pixels.as_mut_slice()),
            output.width(),
            output.height(),
            output.width() as usize * 4,
            PixelFormat::Bgra8888,
            None,
        )
        .map_err(|error| raster_error("translated backdrop output allocation failed", error))?;
        update.backdrop_filter_alloc_ns = update
            .backdrop_filter_alloc_ns
            .saturating_add(alloc_started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
        let offset = SkMatrix::Translate(-output.x() as f32, -output.y() as f32);
        let mut filter_matrix = offset.clone();
        filter_matrix.preConcat(local);
        let build_started = std::time::Instant::now();
        let filter = raster::execution::BuildTranslatedFilterOperations(
            filters,
            &SkM44::from(&filter_matrix),
        )?;
        update.backdrop_filter_build_ns = update
            .backdrop_filter_build_ns
            .saturating_add(build_started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
        let mut paint = SkPaint::default();
        paint.setImageFilter(filter);
        paint.setBlendMode(SkBlendMode::kSrcOver);
        target.set_matrix(&offset);
        let sampling = SkSamplingOptions::with_filter(SkFilterMode::kNearest);
        if let Some(crop) = &crop {
            let snapshot_started = std::time::Instant::now();
            let image = crop.image()?;
            update.backdrop_filter_snapshot_ns = update
                .backdrop_filter_snapshot_ns
                .saturating_add(snapshot_started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
            let local_matrix = SkMatrix::Translate(output.x() as f32, output.y() as f32);
            let shader = image
                .makeShaderWithMatrix(
                    SkTileMode::kMirror,
                    SkTileMode::kMirror,
                    &sampling,
                    &local_matrix,
                )
                .ok_or_else(|| io::Error::other("translated backdrop mirror shader failed"))?;
            paint.setShader(Some(shader));
            let draw_started = std::time::Instant::now();
            unsafe { target.draw_rect(&rect(reverse), &paint) }
                .map_err(|error| raster_error("translated backdrop mirror draw failed", error))?;
            update.backdrop_filter_draw_ns = update
                .backdrop_filter_draw_ns
                .saturating_add(draw_started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
        } else {
            let snapshot_started = std::time::Instant::now();
            let image = source.image()?;
            update.backdrop_filter_snapshot_ns = update
                .backdrop_filter_snapshot_ns
                .saturating_add(snapshot_started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
            let source_rect =
                SkRect::MakeLTRB(0., 0., source.rect.width() as f32, source.rect.height() as f32);
            let destination = Rect::FromXYWH(output.x(), output.y(), source.rect.width(), source.rect.height());
            let draw_started = std::time::Instant::now();
            unsafe {
                target.draw_image_rect(
                    &image,
                    Some(&source_rect),
                    &rect(destination),
                    &sampling,
                    Some(&paint),
                    SrcRectConstraint::kFast_SrcRectConstraint,
                )
            }
            .map_err(|error| raster_error("translated backdrop source draw failed", error))?;
            update.backdrop_filter_draw_ns = update
                .backdrop_filter_draw_ns
                .saturating_add(draw_started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
        }
        let finish_started = std::time::Instant::now();
        target
            .finish()
            .map_err(|error| raster_error("translated backdrop output finish failed", error))?;
        update.backdrop_filter_finish_ns = update
            .backdrop_filter_finish_ns
            .saturating_add(finish_started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
        result.drawn_rect = result.rect;
        Ok(result)
    }

    fn FilterAndClipBackdrop(
        captured: &PassBacking,
        filters: &FilterOperations,
        bounds: Option<&SkPath>,
        filter_matrix: &SkMatrix,
        image_tf: &SkMatrix,
        output: Rect,
        opacity: f32,
        update: &mut RenderUpdate,
    ) -> io::Result<PassBacking> {
        let filter_started = std::time::Instant::now();
        let filtered = Self::ApplyBackdropFilterWithExactOutputSize(
            filters,
            captured,
            filter_matrix,
            output,
            update,
        )?;
        update.backdrop_filter_ns = update
            .backdrop_filter_ns
            .saturating_add(filter_started.elapsed().as_nanos().min(u64::MAX as u128) as u64);

        let clip_started = std::time::Instant::now();
        let mut clipped = PassBacking::new(Rect::FromXYWH(0, 0, output.width(), output.height()))?;
        {
            let mut clip_target = RasterTarget::new(
                bytemuck::cast_slice_mut(clipped.pixels.as_mut_slice()),
                output.width(),
                output.height(),
                output.width() as usize * 4,
                PixelFormat::Bgra8888,
                None,
            )
            .map_err(|error| raster_error("translated backdrop clip allocation failed", error))?;
            if let Some(path) = bounds {
                let mut clip_matrix = image_tf.clone();
                clip_matrix.preConcat(filter_matrix);
                clip_target.set_matrix(&clip_matrix);
                clip_target.clip_path(path, SkClipOp::kIntersect, true);
                clip_target.set_matrix(SkMatrix::I());
            }
            let image = filtered.image()?;
            let image_rect = SkRect::MakeLTRB(0., 0., output.width() as f32, output.height() as f32);
            let mut paint = SkPaint::default();
            paint.setAlphaf(opacity);
            paint.setBlendMode(SkBlendMode::kSrcOver);
            unsafe {
                clip_target.draw_image_rect(
                    &image,
                    Some(&image_rect),
                    &image_rect,
                    &SkSamplingOptions::with_filter(SkFilterMode::kNearest),
                    Some(&paint),
                    SrcRectConstraint::kStrict_SrcRectConstraint,
                )
            }
            .map_err(|error| raster_error("translated backdrop clip draw failed", error))?;
            clip_target
                .finish()
                .map_err(|error| raster_error("translated backdrop clip finish failed", error))?;
            clipped.drawn_rect = clipped.rect;
        };
        update.backdrop_clip_ns = update
            .backdrop_clip_ns
            .saturating_add(clip_started.elapsed().as_nanos().min(u64::MAX as u128) as u64);

        Ok(clipped)
    }

    /// Source: components/viz/service/display/software_renderer.cc:888-1028.
    fn DrawBackdropFilter(
        backdrops: &mut BTreeMap<RenderPassId, BlurredBackdrop>,
        id: RenderPassId,
        target: &mut RasterTarget<'_>,
        update: &mut RenderUpdate,
        filters: &paint_artifact::cc::paint::filter_operations::FilterOperations,
        bounds: Option<&SkPath>,
        filter_matrix: &SkMatrix,
        visible: Rect,
        opacity: f32,
        viewport: Size,
        mask: Option<(Arc<dyn SkImage>, SkRect, Rect, SkSamplingOptions)>,
    ) -> io::Result<()> {
        if filters.IsEmpty() || opacity == 0. {
            return Ok(());
        }
        let content = if let Some(path) = bounds {
            filter_matrix.mapRect_value(path.getBounds())
        } else {
            rect(visible)
        };
        if !content.isFinite() || content.isEmpty() {
            return Ok(());
        }
        let content = SkRect::MakeLTRB(
            content.left().floor(),
            content.top().floor(),
            content.right().ceil(),
            content.bottom().ceil(),
        );
        let matrix = target.local_to_device().asM33();
        let Some(inverse) = matrix.invert() else {
            return Ok(());
        };
        let device = matrix.mapRect_value(&content);
        if !device.isFinite() || device.isEmpty() {
            return Ok(());
        }
        let left = (device.left().floor() as i32).max(0);
        let top = (device.top().floor() as i32).max(0);
        let right = (device.right().ceil() as i32).min(viewport.width());
        let bottom = (device.bottom().ceil() as i32).min(viewport.height());
        if right <= left || bottom <= top {
            return Ok(());
        }
        let device_rect = SkRect::MakeLTRB(left as f32, top as f32, right as f32, bottom as f32);
        let content = inverse.mapRect_value(&device_rect);
        if !content.isFinite() || content.isEmpty() {
            return Ok(());
        }
        let output_left = content.left().floor() as i32;
        let output_top = content.top().floor() as i32;
        let output_right = content.right().ceil() as i32;
        let output_bottom = content.bottom().ceil() as i32;
        let output = Rect::FromXYWH(
            output_left,
            output_top,
            output_right - output_left,
            output_bottom - output_top,
        );
        if output.IsEmpty() {
            return Ok(());
        }

        let readback_started = std::time::Instant::now();
        let mut captured = PassBacking::new(Rect::FromXYWH(0, 0, right - left, bottom - top))?;
        let info = image_info(
            captured.rect.width(),
            captured.rect.height(),
            viz_common::shared_image_format::SinglePlaneFormat::BGRA_8888,
        )?;
        let row_bytes = captured.rect.width() as usize * 4;
        if !target
            .read_pixels(
                &info,
                bytemuck::cast_slice_mut(captured.pixels.as_mut_slice()),
                row_bytes,
                left,
                top,
            )
            .map_err(|error| raster_error("translated backdrop readback failed", error))?
        {
            return Ok(());
        }
        captured.drawn_rect = captured.rect;
        update.backdrop_readback_ns = update
            .backdrop_readback_ns
            .saturating_add(readback_started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
        let mut image_tf = SkMatrix::Translate(-(left as f32), -(top as f32));
        image_tf.preConcat(&matrix);
        // For an unclipped integer translation, input and output have the
        // same origin and extent. No destination coordinates enter the blur.
        let reusable = image_tf.isIdentity()
            && output == captured.rect
            && filters.size() == 1
            && filters.at(0).r#type() == FilterType::BLUR;
        let previous = backdrops.remove(&id).filter(|old| {
            reusable
                && old.source.rect == captured.rect
                && old.filters == *filters
                && old.local == *filter_matrix
                && old.bounds.as_ref() == bounds
                && old.opacity == opacity
                && old.source.pixels.as_slice() == captured.pixels.as_slice()
        });
        let clipped = if let Some(old) = previous {
            old.clipped
        } else {
            Self::FilterAndClipBackdrop(
                &captured, filters, bounds, filter_matrix, &image_tf, output, opacity, update,
            )?
        };
        let composite_started = std::time::Instant::now();
        let clipped_image = clipped.image()?;
        // Bound retained storage to one viewport each for source and result.
        if reusable {
            let occupied: u64 = backdrops.values().map(|b| b.source.rect.size().Area64()).sum();
            if output.size().Area64() <= viewport.Area64().saturating_sub(occupied) {
                backdrops.insert(id, BlurredBackdrop {
                    source: captured,
                    filters: filters.clone(),
                    local: filter_matrix.clone(),
                    bounds: bounds.cloned(),
                    opacity,
                    clipped,
                });
            }
        }
        let Some(image_tf_inv) = image_tf.invert() else {
            return Ok(());
        };
        target.save();
        let draw_result = (|| -> io::Result<()> {
            let mut clip_matrix = matrix.clone();
            clip_matrix.preConcat(&image_tf_inv);
            target.set_matrix(&clip_matrix);
            target.clip_rect(
                &SkRect::MakeLTRB(0., 0., output.width() as f32, output.height() as f32),
                SkClipOp::kIntersect,
                false,
            );
            target.set_matrix(&matrix);
            if mask.is_some() {
                target.save_layer(None, None).map_err(|error| {
                    raster_error("translated backdrop mask layer failed", error)
                })?;
            }
            let sampling = SkSamplingOptions::with_filter(SkFilterMode::kNearest);
            // The device clip above is exactly the image rectangle for a
            // pixel-aligned translation. No nearest sample can be outside it.
            let tile = if image_tf.isIdentity() { SkTileMode::kClamp } else { SkTileMode::kDecal };
            let shader = clipped_image
                .makeShaderWithMatrix(
                    tile,
                    tile,
                    &sampling,
                    &image_tf_inv,
                )
                .ok_or_else(|| io::Error::other("translated backdrop decal shader failed"))?;
            let mut paint = SkPaint::default();
            paint.setShader(Some(shader));
            paint.setBlendMode(SkBlendMode::kSrcOver);
            unsafe { target.draw_rect(&rect(visible), &paint) }
                .map_err(|error| raster_error("translated backdrop shader draw failed", error))?;
            if let Some((image, source, dest, sampling)) = &mask {
                let mut paint = SkPaint::default();
                paint.setBlendMode(SkBlendMode::kDstIn);
                unsafe {
                    target.draw_image_rect(
                        image,
                        Some(source),
                        &rect(*dest),
                        sampling,
                        Some(&paint),
                        SrcRectConstraint::kFast_SrcRectConstraint,
                    )
                }
                .map_err(|error| raster_error("translated backdrop mask draw failed", error))?;
                target.restore().map_err(|error| {
                    raster_error("translated backdrop mask layer restore failed", error)
                })?;
            }
            Ok(())
        })();
        let restore_result = target
            .restore()
            .map_err(|error| raster_error("translated backdrop shader restore failed", error));
        let result = draw_result.and(restore_result);
        update.backdrop_composite_ns = update
            .backdrop_composite_ns
            .saturating_add(composite_started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
        result
    }

    fn DidChangeVisibility(&mut self, visible: bool) {
        if !visible {
            self.backdrops.clear();
        }
    }

    fn UpdateRenderPassTextures(
        &mut self,
        _input: &VizOutput,
        requirements: &BTreeMap<RenderPassId, RenderPassRequirements>,
    ) -> io::Result<()> {
        self.backdrops.retain(|id, _| requirements.contains_key(id));
        let mut delete = Vec::new();
        for (id, backing) in &self.render_pass_bitmaps {
            let Some(required) = requirements.get(id) else {
                delete.push(*id);
                continue;
            };
            if backing.rect.width() < required.size.width()
                || backing.rect.height() < required.size.height()
            {
                delete.push(*id);
            }
        }
        for id in delete {
            self.render_pass_bitmaps.remove(&id);
        }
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
            .map_or(Size::default(), |backing| backing.rect.size())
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

    fn QueueDrawQuad(&mut self, index: usize, draw_region: Option<&[PointF; 4]>) {
        self.pending_draws.push(PendingDraw {
            index,
            draw_region: draw_region.copied(),
            scissor_rect: self.scissor_rect,
        });
    }

    fn DrawPendingIntoTarget(
        &mut self,
        input: &VizOutput,
        pass: &AggregatedRenderPass,
        draws: Vec<PendingDraw>,
        pending_clear: Option<PendingClear>,
        pixels: &mut [u32],
        width: i32,
        height: i32,
        row_bytes: usize,
        format: PixelFormat,
    ) -> io::Result<()> {
        let trace_pixel = (self.direct_root_pass == Some(pass.RenderPassId()))
            .then(|| std::env::var("RECHROM_TRACE_COMPOSITOR_PIXEL").ok())
            .flatten()
            .and_then(|value| {
                let (x, y) = value.split_once(',')?;
                Some((x.parse::<i32>().ok()?, y.parse::<i32>().ok()?))
            })
            .filter(|(x, y)| *x >= 0 && *y >= 0 && *x < width && *y < height);
        let mut creation = browser_tracing::span("renderer", "Renderer.Skia.CreateTarget");
        creation.set(
            "direct_root",
            (self.direct_root_pass == Some(pass.RenderPassId())) as u8 as f64,
        );
        creation.set("transparent", pass.has_transparent_background as u8 as f64);
        creation.set("clear", pending_clear.is_some() as u8 as f64);
        let target_started = self.profile_input.then(std::time::Instant::now);
        let target = RasterTarget::new(
            bytemuck::cast_slice_mut(pixels),
            width,
            height,
            row_bytes,
            format,
            None,
        );
        drop(creation);
        match target {
            Ok(mut target) => {
                if let Some(started) = target_started {
                    self.update.target_create_ns = self
                        .update
                        .target_create_ns
                        .saturating_add(started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
                }
                let draw_result = (|| -> io::Result<()> {
                    if let Some(clear) = pending_clear {
                        let mut trace =
                            browser_tracing::span("renderer", "Renderer.Skia.ClearFramebuffer");
                        trace.set("scissored", clear.scissor.is_some() as u8 as f64);
                        let bounds = clear.scissor.unwrap_or(Rect::FromXYWH(0, 0, width, height));
                        trace.set("pixels", f64::from(bounds.width()) * f64::from(bounds.height()));
                        let clear_started = self.profile_input.then(std::time::Instant::now);
                        clear.ClearCanvas(&mut target)?;
                        if let Some(started) = clear_started {
                            self.update.target_clear_ns =
                                self.update.target_clear_ns.saturating_add(
                                    started.elapsed().as_nanos().min(u64::MAX as u128) as u64,
                                );
                        }
                    }
                    for draw in draws {
                        self.scissor_rect = draw.scissor_rect;
                        let before = trace_pixel
                            .map(|(x, y)| Self::TraceTargetPixel(&mut target, x, y))
                            .transpose()?;
                        self.DrawQuadIntoTarget(
                            &mut target,
                            input,
                            pass,
                            draw.index,
                            draw.draw_region.as_ref(),
                        )?;
                        if let (Some((x, y)), Some(before)) = (trace_pixel, before) {
                            let after = Self::TraceTargetPixel(&mut target, x, y)?;
                            if after != before {
                                let quad = &pass.Quads()[draw.index];
                                let tile = match &quad.material {
                                    QuadMaterial::Tile {
                                        resource_id,
                                        tex_coord_rect,
                                        nearest_neighbor,
                                        force_anti_aliasing_off,
                                    } => Some((
                                        resource_id,
                                        tex_coord_rect,
                                        nearest_neighbor,
                                        force_anti_aliasing_off,
                                    )),
                                    _ => None,
                                };
                                let shared = quad
                                    .geometry
                                    .shared_quad_state
                                    .and_then(|id| pass.TrySharedQuadState(id));
                                eprintln!(
                                    "compositor-pixel ({},{}) pass={:?} quad={} material={:?} tile={:?} before={:?} after={:?} rect={:?} visible={:?} layer={} opacity={} blend={:?} clip={:?} layer_rect={:?} mask={:?} transform={:?}",
                                    x,
                                    y,
                                    pass.RenderPassId(),
                                    draw.index,
                                    std::mem::discriminant(&quad.material),
                                    tile,
                                    before,
                                    after,
                                    quad.geometry.rect,
                                    quad.geometry.visible_rect,
                                    shared.map_or(0, |state| state.layer_id),
                                    shared.map_or(1.0, |state| state.opacity),
                                    shared.map(|state| state.blend_mode),
                                    shared.and_then(|state| state.clip_rect),
                                    shared.map(|state| state.quad_layer_rect),
                                    shared.map(|state| &state.mask_filter_info),
                                    shared.map(|state| &state.quad_to_target_transform),
                                );
                            }
                        }
                    }
                    Ok(())
                })();
                let finish_started = self.profile_input.then(std::time::Instant::now);
                let finish_result = target.finish().map_err(|error| {
                    raster_error("translated render-pass target finish failed", error)
                });
                if let Some(started) = finish_started {
                    self.update.target_finish_ns = self
                        .update
                        .target_finish_ns
                        .saturating_add(started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
                }
                match (draw_result, finish_result) {
                    (Ok(()), Ok(())) => Ok(()),
                    (Err(error), _) | (_, Err(error)) => Err(error),
                }
            }
            Err(error) => Err(raster_error(
                "translated render-pass target creation failed",
                error,
            )),
        }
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
        if self.video_bypass_passes.contains(&id) {
            self.pending_draws.clear();
            self.pending_clear = None;
            if let Some(backing) = self.render_pass_bitmaps.get_mut(&id) {
                backing.drawn_rect = self.current_rect;
            }
            return Ok(());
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
        let result = self.DrawPendingIntoTarget(
            input,
            pass,
            draws,
            pending_clear,
            backing.pixels.as_mut_slice(),
            backing.rect.width(),
            backing.rect.height(),
            backing.rect.width() as usize * 4,
            PixelFormat::Bgra8888,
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
        self.current_pass = None;
        self.pending_draws.clear();
        self.pending_clear = None;
        self.render_pass_bitmaps.clear();
        self.backdrops.clear();
        self.framebuffer_damage.clear();
        self.drawn_damage.clear();
        self.frame_target = None;
        self.direct_root_pass = None;
    }
}

impl RendererBackend for TranslatedSoftwareRenderer {
    type Target = RenderTarget;

    fn Configure(&mut self, settings: &RendererSettings) {
        self.settings = settings.clone();
    }

    fn ValidateTarget(&self, input: &VizOutput, target: &RenderTarget) -> io::Result<Size> {
        validate_target(input, target)?;
        Ok(Size::new(target.width as i32, target.height as i32))
    }

    fn BindFrameTarget(&mut self, input: &VizOutput, target: RenderTarget) -> io::Result<()> {
        Self::BindFrameTarget(self, input, target)
    }

    fn ReleaseFrameTarget(
        &mut self,
        input: &VizOutput,
    ) -> io::Result<(RenderUpdate, RenderTarget)> {
        Self::ReleaseFrameTarget(self, input)
    }

    fn IsRootFrameTarget(&self, id: RenderPassId) -> bool {
        Self::IsRootFrameTarget(self, id)
    }

    fn CanPartialSwap(&self) -> bool {
        Self::CanPartialSwap(self)
    }

    fn BeginDrawingFrame(&mut self, input: &VizOutput) -> io::Result<()> {
        Self::BeginDrawingFrame(self, input)
    }

    fn FinishDrawingFrame(&mut self) -> io::Result<()> {
        Self::FinishDrawingFrame(self)
    }

    fn EnsureScissorTestDisabled(&mut self) {
        Self::EnsureScissorTestDisabled(self)
    }

    fn SetScissorTestRect(&mut self, rect: Rect) {
        Self::SetScissorTestRect(self, rect)
    }

    fn BeginDrawingRenderPass(
        &mut self,
        pass: &AggregatedRenderPass,
        needs_clear: bool,
        update: Rect,
        viewport: Size,
    ) -> io::Result<()> {
        Self::BeginDrawingRenderPass(self, pass, needs_clear, update, viewport)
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
        Self::FinishDrawingRenderPass(self, input, pass)
    }

    fn GetCurrentFramebufferDamage(&self, id: RenderPassId) -> Rect {
        Self::GetCurrentFramebufferDamage(self, id)
    }

    fn DidChangeVisibility(&mut self, visible: bool) {
        Self::DidChangeVisibility(self, visible)
    }

    fn UpdateRenderPassTextures(
        &mut self,
        input: &VizOutput,
        requirements: &BTreeMap<RenderPassId, RenderPassRequirements>,
    ) -> io::Result<()> {
        Self::UpdateRenderPassTextures(self, input, requirements)
    }

    fn AllocateRenderPassResourceIfNeeded(
        &mut self,
        id: RenderPassId,
        requirements: &RenderPassRequirements,
    ) -> io::Result<()> {
        Self::AllocateRenderPassResourceIfNeeded(self, id, requirements)
    }

    fn IsRenderPassResourceAllocated(&self, id: RenderPassId) -> bool {
        Self::IsRenderPassResourceAllocated(self, id)
    }

    fn GetRenderPassBackingPixelSize(&self, id: RenderPassId) -> Size {
        Self::GetRenderPassBackingPixelSize(self, id)
    }

    fn SetRenderPassBackingDrawnRect(&mut self, id: RenderPassId, rect: Rect) {
        Self::SetRenderPassBackingDrawnRect(self, id, rect)
    }

    fn GetRenderPassBackingDrawnRect(&self, id: RenderPassId) -> Rect {
        Self::GetRenderPassBackingDrawnRect(self, id)
    }

    fn AbortDrawingFrame(&mut self) {
        Self::AbortDrawingFrame(self)
    }
}

#[cfg(test)]
mod tests {
    use super::{CanDrawRootDirect, PendingClear, PixelFormat, RasterTarget, SK_ColorBLUE};
    use gfx::geometry::Rect;

    #[test]
    fn backdrop_reuse_requires_identical_pixels_and_filter() {
        use super::{
            BTreeMap, FilterOperations, RenderPassId, RenderUpdate, SkMatrix,
            TranslatedSoftwareRenderer,
        };
        use paint_artifact::cc::paint::filter_operation::FilterOperation;

        let mut cache = BTreeMap::new();
        let mut draw = |color: u32, sigma: f32| {
            let mut pixels = vec![0xff00_0000_u32; 32 * 32];
            pixels[..512].fill(color);
            let mut target = RasterTarget::new(
                bytemuck::cast_slice_mut(&mut pixels),
                32,
                32,
                128,
                PixelFormat::Bgra8888,
                None,
            )
            .unwrap();
            let rect = Rect::FromXYWH(0, 0, 32, 32);
            let mut update = RenderUpdate::default();
            let filters = FilterOperations::new(vec![FilterOperation::CreateBlurFilter(sigma)]);
            TranslatedSoftwareRenderer::DrawBackdropFilter(
                &mut cache,
                RenderPassId(1),
                &mut target,
                &mut update,
                &filters,
                None,
                &SkMatrix::I(),
                rect,
                1.,
                rect.size(),
                None,
            )
            .unwrap();
            target.finish().unwrap();
            (pixels, update)
        };
        let (first, _) = draw(0xffff_ffff, 3.);
        let (same, update) = draw(0xffff_ffff, 3.);
        assert_eq!(same, first);
        assert_eq!(update.backdrop_filter_ns, 0);
        let (changed, _) = draw(0xffff_0000, 3.);
        assert_ne!(changed, first);
        let (sharper, _) = draw(0xffff_0000, 1.);
        assert_ne!(sharper, changed);
    }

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
