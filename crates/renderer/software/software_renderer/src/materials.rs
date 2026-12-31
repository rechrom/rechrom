//! Draw ordinary quad materials and position Picture playback.
#![allow(non_snake_case)]
use crate::{adapter::*, PicturePlayback, SoftwareRenderer};
use gfx::geometry::RectF;
use skia::{
    include::core::{
        SkClipOp::SkClipOp,
        SkSamplingOptions::{SkFilterMode, SkSamplingOptions},
    },
    raster_target::RasterTarget,
    src::core::{
        SkBlendMode::SkBlendMode,
        SkCanvas::SrcRectConstraint,
        SkMatrix::SkMatrix,
        SkPaint::{SkPaint, Style},
    },
};
use software_contracts::{raster_error, rect};
use std::io;
use viz::{
    adapter::VizOutput,
    common::quads::aggregated_render_pass::{DrawQuad, SharedQuadState},
};
use viz_common::draw_quad::QuadMaterial;

impl SoftwareRenderer {
    pub(super) fn DrawSolidColorQuad(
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
    pub(super) fn DrawUnsupportedQuad(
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

    pub(super) fn DrawDebugBorderQuad(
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

    // Source: components/viz/service/display/software_renderer.cc:494-513.
    // The Canvas owns clip, matrix, sprite selection and pixel format dispatch.
    pub(super) fn DrawTileQuad(
        &mut self,
        target: &mut RasterTarget<'_>,
        input: &VizOutput,
        quad: &DrawQuad,
        shared: &SharedQuadState,
        blend: SkBlendMode,
        antialias: bool,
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
        let sampling = SkSamplingOptions::with_filter(if *nearest_neighbor {
            SkFilterMode::kNearest
        } else {
            SkFilterMode::kLinear
        });
        if self.profile_input {
            let transform = shared.quad_to_target_transform.as_source();
            let fractional = |value: f32| (value - value.round()).abs() > 1. / 4096.;
            let fractional_source = fractional(source.x())
                || fractional(source.y())
                || fractional(source.right())
                || fractional(source.bottom());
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
        let image_started = self.profile_input.then(std::time::Instant::now);
        let image = lease_image(lease)?;
        if let Some(started) = image_started {
            self.update.tile_image_ns = self
                .update
                .tile_image_ns
                .saturating_add(started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
        }
        let mut paint = SkPaint::default();
        paint.setAlphaf(shared.opacity.clamp(0., 1.));
        paint.setBlendMode(blend);
        paint.setAntiAlias(antialias);
        let draw_started = self.profile_input.then(std::time::Instant::now);
        let result = unsafe {
            target.draw_image_rect(
                &image,
                Some(&rectf(source)),
                &rect(quad.geometry.visible_rect),
                &sampling,
                Some(&paint),
                SrcRectConstraint::kStrict_SrcRectConstraint,
            )
        }
        .map_err(|error| raster_error("translated tile draw failed", error));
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
    pub(super) fn DrawTextureQuad(
        &mut self,
        target: &mut RasterTarget<'_>,
        input: &VizOutput,
        quad: &DrawQuad,
        shared: &SharedQuadState,
        blend: SkBlendMode,
        antialias: bool,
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
            let image = video_image(self.video.as_mut(), lease.as_ref(), size)?;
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
        self.DrawTileQuad(target, input, &tile, shared, blend, antialias)
    }

    // Source: components/viz/service/display/software_renderer.cc:393-431.
    // Picture geometry belongs to SoftwareRenderer; PaintOp execution remains
    // in raster's translated replay adapter and uses this exact live pass
    // target. No tile allocation or RasterEngine resource is introduced here.
    pub(super) fn DrawPictureQuad(
        &mut self,
        target: &mut RasterTarget<'_>,
        quad: &DrawQuad,
        shared: &SharedQuadState,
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
        let list = display_item_list
            .as_deref()
            .ok_or_else(|| io::Error::other("Picture quad lacks display list"))?;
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
        target.concat(&content);
        target.translate(-content_rect.x() as f32, -content_rect.y() as f32);
        target.clip_rect(&rect(*content_rect), SkClipOp::kIntersect, false);
        target.scale(*contents_scale, *contents_scale);
        let draw_result = self.pictures.Replay(
            target,
            PicturePlayback {
                list,
                nearest_neighbor: *nearest_neighbor,
                scrolls: raster_inducing_scroll_offsets,
                opacity: shared.opacity,
                image_animation_map,
            },
        );
        let restore_result = target
            .restore()
            .map_err(|error| raster_error("translated Picture geometry restore failed", error));
        draw_result.and(restore_result)
    }
}
