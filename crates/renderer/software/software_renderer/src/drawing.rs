//! Queue and flush one pass, applying per-quad geometry and clip state.
#![allow(non_snake_case)]
use crate::{adapter::*, PendingClear, PendingDraw, SoftwareRenderer};
use gfx::geometry::{PointF, Rect};
use skia::{
    include::core::{SkClipOp::SkClipOp, SkPathTypes::SkPathFillType},
    raster_target::{PixelFormat, RasterTarget},
    src::core::{SkBlendMode::SkBlendMode, SkMatrix::SkMatrix, SkPathBuilder::SkPathBuilder},
};
use software_contracts::{image_info, raster_error, rect};
use std::io;
use viz::adapter::{AggregatedRenderPass, VizOutput};
use viz_common::{draw_quad::QuadMaterial, SkBlendMode as BlendMode};

impl SoftwareRenderer {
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
        target.save();
        let draw_result = (|| -> io::Result<()> {
            if let Some(scissor) = scissor {
                target.clip_rect(&rect(scissor), SkClipOp::kIntersect, false);
            }
            target.set_matrix(&SkMatrix::Translate(
                -current_rect.x() as f32,
                -current_rect.y() as f32,
            ));
            if render_contracts::ShouldApplyRoundedCorner(quad, shared) {
                target.clip_rrect(
                    &rrect(&shared.mask_filter_info.rounded_corner_bounds),
                    SkClipOp::kIntersect,
                    true,
                );
            }
            // A perspective quad keeps its projective SkMatrix, as Chromium's
            // TransformToFlattenedSkMatrix does; a non-finite one draws
            // nothing (SkCanvas quickReject), so the quad is skipped.
            let Some(transform) = matrix(shared.quad_to_target_transform.as_source(), current_rect)
            else {
                return Ok(());
            };
            target.set_matrix(&transform);
            let antialias = if self.settings.force_antialiasing
                || !is_scale_and_integer_translate(&transform)
            {
                let exterior = quad.geometry.rect == shared.quad_layer_rect;
                self.settings.allow_antialiasing && (self.settings.force_antialiasing || exterior)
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
                        self.DrawTileQuad(target, input, quad, shared, blend, antialias)?;
                        self.update.tile_quads += 1;
                    }
                    QuadMaterial::Texture { .. } => {
                        self.DrawTextureQuad(target, input, quad, shared, blend, antialias)?;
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
                        self.DrawPictureQuad(target, quad, shared)?;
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

    pub(super) fn QueueDrawQuad(&mut self, index: usize, draw_region: Option<&[PointF; 4]>) {
        self.pending_draws.push(PendingDraw {
            index,
            draw_region: draw_region.copied(),
            scissor_rect: self.scissor_rect,
        });
    }

    pub(super) fn DrawPendingIntoTarget(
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
                        trace.set(
                            "pixels",
                            f64::from(bounds.width()) * f64::from(bounds.height()),
                        );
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
}
