//! Draw a child pass from its backing or directly from a video lease.
#![allow(non_snake_case)]
use crate::{adapter::*, Backdrop, BackdropMask, Foreground, SoftwareRenderer};
use gfx::geometry::{Rect, Size};
use render_contracts::RendererBackend;
use skia::{
    include::core::{
        SkClipOp::SkClipOp,
        SkSamplingOptions::{SkFilterMode, SkSamplingOptions},
        SkTileMode::SkTileMode,
    },
    raster_target::{N32BlitMode, RasterTarget},
    src::core::{
        SkBlendMode::SkBlendMode, SkCanvas::SrcRectConstraint, SkMatrix::SkMatrix,
        SkPaint::SkPaint, SkRect::SkRect,
    },
};
use software_contracts::{raster_error, rect};
use std::io;
use viz::{
    adapter::{AggregatedRenderPass, VizOutput},
    common::quads::aggregated_render_pass::{DrawQuad, SharedQuadState},
};
use viz_common::draw_quad::QuadMaterial;

impl SoftwareRenderer {
    pub(super) fn CanBypassVideoRenderPass(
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

    pub(super) fn DrawRenderPassQuad(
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
        if self.CanPassBeDrawnDirectly(*render_pass_id) {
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
            self.filters.ApplyImageFilter(Foreground {
                filters: child.Filters(),
                source: backing,
                local: &local,
                quad: quad.geometry.rect,
            })?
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
        if !child.BackdropFilters().IsEmpty() && shared.opacity != 0. {
            debug_assert!(
                child.Filters().IsEmpty(),
                "Filters should always be in a separate Effect node"
            );
            target.save();
            target.clip_rect(&rect(visible), SkClipOp::kIntersect, false);
            let mask = mask_image.as_ref().map(|image| BackdropMask {
                image,
                source: &mask_source,
                dest,
                sampling: &sampling,
            });
            let draw_result = self.filters.DrawBackdropFilter(
                target,
                &mut self.update,
                Backdrop {
                    id: *render_pass_id,
                    filters: child.BackdropFilters(),
                    bounds: child.BackdropFilterBounds(),
                    filter_matrix: &local,
                    visible: quad.geometry.visible_rect,
                    opacity: shared.opacity,
                    viewport: self.current_rect.size(),
                    mask,
                },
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
                    bytemuck::cast_slice(backing.pixels()),
                    backing.rect().width(),
                    backing.rect().height(),
                    backing.rect().width() as usize * 4,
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
        // SoftwareRenderer::DrawRenderPassQuad (software_renderer.cc:537-590).
        // An unfiltered image shader must clamp at the drawn content edge.
        // The direct N32 blit above already reads only the requested rows.
        let image = if let Some((filtered, _)) = &filter_image {
            filtered.image()?
        } else if let Some(backing) = backing {
            backing.image_for_size(source_size)?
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
                .makeShaderWithMatrix(
                    SkTileMode::kClamp,
                    SkTileMode::kClamp,
                    &sampling,
                    &content_mat,
                )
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
        let image = video_image(
            self.video.as_mut(),
            lease.as_ref(),
            Size::new(output_width, output_height),
        )?;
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
}
