use foundation::IdMap;
use gfx::geometry::Rect;
use paint_artifact::cc::paint::{
    filter_operation::FilterType, filter_operations::FilterOperations,
};
use render_contracts::{RenderPassRequirements, RenderUpdate};
use skia::{
    include::core::{
        SkClipOp::SkClipOp,
        SkSamplingOptions::{SkFilterMode, SkSamplingOptions},
        SkTileMode::SkTileMode,
    },
    raster_target::{PixelFormat, RasterTarget},
    src::core::{
        SkBlendMode::SkBlendMode, SkCanvas::SrcRectConstraint, SkM44::SkM44, SkMatrix::SkMatrix,
        SkPaint::SkPaint, SkPath::SkPath, SkPoint::SkPoint, SkRect::SkRect,
    },
};
use software_contracts::{
    image_info, raster_error, rect, Backdrop, BackdropMask, Foreground, IRenderPassFilterEngine,
    PassBacking,
};
use std::{collections::BTreeMap, io};
use viz_common::draw_quad::RenderPassId;

/// Filter bounds consume only SkMatrix::mapVector. This adapter keeps the
/// translated SkMatrix concrete type inside the translated renderer while the
/// Paint contract carries only that semantic operation.
struct TranslatedFilterMapTransform<'a>(&'a SkMatrix);

impl paint_artifact::cc::paint::filter_operation::FilterMapTransform
    for TranslatedFilterMapTransform<'_>
{
    fn MapVector(&self, x: f32, y: f32) -> (f32, f32) {
        let mapped = self.0.mapVector(SkPoint::make(x, y));
        (mapped.x(), mapped.y())
    }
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

/// Source: components/viz/service/display/software_renderer.cc:842-872.
fn ApplyBackdropFilterWithExactOutputSize(
    filters: &FilterOperations,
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
            bytemuck::cast_slice_mut(crop.pixels_mut()),
            output.width(),
            output.height(),
            output.width() as usize * 4,
            PixelFormat::N32,
            None,
        )
        .map_err(|error| raster_error("translated backdrop crop allocation failed", error))?;
        let image = source.image()?;
        let source_rect = SkRect::MakeLTRB(
            0.,
            0.,
            source.rect().width() as f32,
            source.rect().height() as f32,
        );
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
        crop.drawn_rect = crop.rect();
        Some(crop)
    } else {
        None
    };

    let alloc_started = std::time::Instant::now();
    let mut result = PassBacking::new(Rect::FromXYWH(0, 0, output.width(), output.height()))?;
    let mut target = RasterTarget::new(
        bytemuck::cast_slice_mut(result.pixels_mut()),
        output.width(),
        output.height(),
        output.width() as usize * 4,
        PixelFormat::N32,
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
    let filter =
        raster::execution::BuildTranslatedFilterOperations(filters, &SkM44::from(&filter_matrix))?;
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
        let source_rect = SkRect::MakeLTRB(
            0.,
            0.,
            source.rect().width() as f32,
            source.rect().height() as f32,
        );
        let destination = Rect::FromXYWH(
            output.x(),
            output.y(),
            source.rect().width(),
            source.rect().height(),
        );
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
    result.drawn_rect = result.rect();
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
    let filtered =
        ApplyBackdropFilterWithExactOutputSize(filters, captured, filter_matrix, output, update)?;
    update.backdrop_filter_ns = update
        .backdrop_filter_ns
        .saturating_add(filter_started.elapsed().as_nanos().min(u64::MAX as u128) as u64);

    let clip_started = std::time::Instant::now();
    let mut clipped = PassBacking::new(Rect::FromXYWH(0, 0, output.width(), output.height()))?;
    {
        let mut clip_target = RasterTarget::new(
            bytemuck::cast_slice_mut(clipped.pixels_mut()),
            output.width(),
            output.height(),
            output.width() as usize * 4,
            PixelFormat::N32,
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
        clipped.drawn_rect = clipped.rect();
    };
    update.backdrop_clip_ns = update
        .backdrop_clip_ns
        .saturating_add(clip_started.elapsed().as_nanos().min(u64::MAX as u128) as u64);

    Ok(clipped)
}

#[derive(Default)]
pub struct RenderPassFilterEngine {
    backdrops: IdMap<RenderPassId, BlurredBackdrop>,
}

impl IRenderPassFilterEngine for RenderPassFilterEngine {
    fn RetainBackdrops(&mut self, requirements: &BTreeMap<RenderPassId, RenderPassRequirements>) {
        self.backdrops.retain(|id, _| requirements.contains_key(id));
    }

    fn ClearBackdrops(&mut self) {
        self.backdrops.clear();
    }

    /// Source: components/viz/service/display/software_renderer.cc:799-840.
    /// Foreground filters render into their expanded forward bounds before
    /// opacity, masks and the render-pass blend are applied by the parent.
    fn ApplyImageFilter(
        &mut self,
        request: Foreground<'_>,
    ) -> io::Result<Option<(PassBacking, Rect)>> {
        let Foreground {
            filters,
            source,
            local,
            quad,
        } = request;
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
            bytemuck::cast_slice_mut(bitmap.pixels_mut()),
            bounds.width(),
            bounds.height(),
            bounds.width() as usize * 4,
            PixelFormat::N32,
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
            let source_rect = SkRect::MakeLTRB(
                0.,
                0.,
                source.rect().width() as f32,
                source.rect().height() as f32,
            );
            let destination = Rect::FromXYWH(
                quad.x(),
                quad.y(),
                source.rect().width(),
                source.rect().height(),
            );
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

    /// Source: components/viz/service/display/software_renderer.cc:888-1028.
    fn DrawBackdropFilter(
        &mut self,
        target: &mut RasterTarget<'_>,
        update: &mut RenderUpdate,
        request: Backdrop<'_>,
    ) -> io::Result<()> {
        let Backdrop {
            id,
            filters,
            bounds,
            filter_matrix,
            visible,
            opacity,
            viewport,
            mask,
        } = request;
        let backdrops = &mut self.backdrops;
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
            captured.rect().width(),
            captured.rect().height(),
            PassBacking::FORMAT,
        )?;
        let row_bytes = captured.rect().width() as usize * 4;
        if !target
            .read_pixels(
                &info,
                bytemuck::cast_slice_mut(captured.pixels_mut()),
                row_bytes,
                left,
                top,
            )
            .map_err(|error| raster_error("translated backdrop readback failed", error))?
        {
            return Ok(());
        }
        captured.drawn_rect = captured.rect();
        update.backdrop_readback_ns = update
            .backdrop_readback_ns
            .saturating_add(readback_started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
        let mut image_tf = SkMatrix::Translate(-(left as f32), -(top as f32));
        image_tf.preConcat(&matrix);
        // For an unclipped integer translation, input and output have the
        // same origin and extent. No destination coordinates enter the blur.
        let reusable = image_tf.isIdentity()
            && output == captured.rect()
            && filters.size() == 1
            && filters.at(0).r#type() == FilterType::BLUR;
        let previous = backdrops.remove(&id).filter(|old| {
            reusable
                && old.source.rect() == captured.rect()
                && old.filters == *filters
                && old.local == *filter_matrix
                && old.bounds.as_ref() == bounds
                && old.opacity == opacity
                && old.source.pixels() == captured.pixels()
        });
        let clipped = if let Some(old) = previous {
            old.clipped
        } else {
            FilterAndClipBackdrop(
                &captured,
                filters,
                bounds,
                filter_matrix,
                &image_tf,
                output,
                opacity,
                update,
            )?
        };
        let composite_started = std::time::Instant::now();
        let clipped_image = clipped.image()?;
        // Bound retained storage to one viewport each for source and result.
        if reusable {
            let occupied: u64 = backdrops
                .values()
                .map(|b| b.source.rect().size().Area64())
                .sum();
            if output.size().Area64() <= viewport.Area64().saturating_sub(occupied) {
                backdrops.insert(
                    id,
                    BlurredBackdrop {
                        source: captured,
                        filters: filters.clone(),
                        local: filter_matrix.clone(),
                        bounds: bounds.cloned(),
                        opacity,
                        clipped,
                    },
                );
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
            let tile = if image_tf.isIdentity() {
                SkTileMode::kClamp
            } else {
                SkTileMode::kDecal
            };
            let shader = clipped_image
                .makeShaderWithMatrix(tile, tile, &sampling, &image_tf_inv)
                .ok_or_else(|| io::Error::other("translated backdrop decal shader failed"))?;
            let mut paint = SkPaint::default();
            paint.setShader(Some(shader));
            paint.setBlendMode(SkBlendMode::kSrcOver);
            unsafe { target.draw_rect(&rect(visible), &paint) }
                .map_err(|error| raster_error("translated backdrop shader draw failed", error))?;
            if let Some(BackdropMask {
                image,
                source,
                dest,
                sampling,
            }) = mask
            {
                let mut paint = SkPaint::default();
                paint.setBlendMode(SkBlendMode::kDstIn);
                unsafe {
                    target.draw_image_rect(
                        image,
                        Some(source),
                        &rect(dest),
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backdrop_reuse_requires_identical_pixels_and_filter() {
        use paint_artifact::cc::paint::{
            filter_operation::FilterOperation, filter_operations::FilterOperations,
        };

        let mut engine = RenderPassFilterEngine::default();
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
            engine
                .DrawBackdropFilter(
                    &mut target,
                    &mut update,
                    Backdrop {
                        id: RenderPassId(1),
                        filters: &filters,
                        bounds: None,
                        filter_matrix: &SkMatrix::I(),
                        visible: rect,
                        opacity: 1.,
                        viewport: rect.size(),
                        mask: None,
                    },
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
        assert_eq!(engine.backdrops.len(), 1);
        engine.RetainBackdrops(&BTreeMap::new());
        assert!(engine.backdrops.is_empty());
    }
}
