//! Host-resource adapters for the source-aligned translated Skia renderer.
//!
//! Viz retains pass topology and immutable resource leases. This module only
//! converts those borrowed values into the concrete translated primitives
//! used for one synchronous draw or publication call.

use crate::{IVideoSamplingEngine, PixelFormat, RenderTarget};
use foundation::IdMap;
use gfx::{
    color4f::Color4f,
    geometry::{RRectF, Rect, RectF, Size},
};
use raster::MapResourceForRead;
use skia::{
    include::core::{
        SkAlphaType::SkAlphaType,
        SkClipOp::SkClipOp,
        SkColorType::SkColorType,
        SkSamplingOptions::{SkFilterMode, SkSamplingOptions},
    },
    raster_target::{PixelFormat as TranslatedPixelFormat, RasterTarget},
    src::{
        core::{
            SkBlendMode::SkBlendMode, SkCanvas::SrcRectConstraint, SkColor::SkColor4f,
            SkData::SkData, SkImageInfo::SkImageInfo, SkMatrix::SkMatrix, SkPaint::SkPaint,
            SkPoint::SkPoint, SkRRect::SkRRect, SkRect::SkRect,
        },
        image::{SkImage::SkImage, SkImage_RasterFactories::RasterFromData},
    },
};
use std::{io, sync::Arc};
use viz::adapter::VizOutput;
use viz_common::{
    draw_quad::RenderPassId,
    raster_resource_lease::RasterResourceLease,
    shared_image_format::{SharedImageFormat, SinglePlaneFormat},
    ResourceId, SkBlendMode as BlendMode,
};

pub(crate) type PassId = RenderPassId;

pub(crate) struct PassBacking {
    pub(crate) rect: Rect,
    pixels: Arc<Vec<u32>>,
    pub(crate) drawn_rect: Rect,
}

impl PassBacking {
    // SoftwareRenderer allocates native 32-bit SkBitmap pass backings.
    // Keep the SkImage metadata in sync with the canvas that populated them.
    pub(crate) const FORMAT: SharedImageFormat = match TranslatedPixelFormat::N32 {
        TranslatedPixelFormat::Rgba8888 => SinglePlaneFormat::RGBA_8888,
        TranslatedPixelFormat::Bgra8888 => SinglePlaneFormat::BGRA_8888,
        TranslatedPixelFormat::Bgrx8888 => unreachable!(),
    };

    pub(crate) fn new(rect: Rect) -> io::Result<Self> {
        let length = (rect.width() as usize)
            .checked_mul(rect.height() as usize)
            .filter(|value| *value <= isize::MAX as usize / 4)
            .ok_or_else(|| io::Error::other("translated render-pass allocation overflow"))?;
        Ok(Self {
            rect,
            pixels: Arc::new(vec![0; length]),
            drawn_rect: Rect::default(),
        })
    }

    pub(crate) fn pixels(&self) -> &[u32] {
        self.pixels.as_slice()
    }

    pub(crate) fn pixels_mut(&mut self) -> &mut [u32] {
        Arc::make_mut(&mut self.pixels).as_mut_slice()
    }

    pub(crate) fn image(&self) -> io::Result<Arc<dyn SkImage>> {
        self.image_for_size(self.rect.size())
    }

    // Source: components/viz/service/display/skia_renderer.cc:326-362.
    // Clamp the shader to valid texels even when the pass allocation is
    // rounded up or reused. The pixels still use the allocation's stride.
    pub(crate) fn image_for_size(&self, size: Size) -> io::Result<Arc<dyn SkImage>> {
        // SkImages::RasterFromData (SkImage_RasterFactories.cpp). Keep the
        // pass alive for immutable readers. Arc::make_mut on the next draw
        // preserves the snapshot only if a reader still holds it.
        unsafe extern "C" fn release(_: *const u8, context: *mut core::ffi::c_void) {
            // Each SkData owns exactly one strong reference from into_raw.
            unsafe { drop(Arc::from_raw(context.cast::<Vec<u32>>())) };
        }
        if size.IsEmpty() || size.width() > self.rect.width() || size.height() > self.rect.height()
        {
            return Err(io::Error::other("invalid render-pass image bounds"));
        }
        let info = image_info(size.width(), size.height(), Self::FORMAT)?;
        let bytes = bytemuck::cast_slice::<u32, u8>(self.pixels());
        let context = Arc::into_raw(self.pixels.clone()).cast_mut().cast();
        // The Vec cannot move its allocation or be modified while SkData
        // holds this reference. The release proc can run on any thread.
        let data =
            unsafe { SkData::MakeWithProc(bytes.as_ptr(), bytes.len(), Some(release), context) };
        unsafe { RasterFromData(&info, Some(data), self.rect.width() as usize * 4) }
            .ok_or_else(|| io::Error::other("translated immutable image allocation failed"))
    }
}

pub(crate) fn raster_error(context: &'static str, error: impl core::fmt::Debug) -> io::Error {
    io::Error::other(format!("{context}: {error:?}"))
}

pub(crate) fn rect(value: Rect) -> SkRect {
    SkRect::MakeLTRB(
        value.x() as f32,
        value.y() as f32,
        value.right() as f32,
        value.bottom() as f32,
    )
}

pub(crate) fn rectf(value: RectF) -> SkRect {
    SkRect::MakeLTRB(value.x(), value.y(), value.right(), value.bottom())
}

pub(crate) fn rrect(value: &RRectF) -> SkRRect {
    let mut result = SkRRect::default();
    result.setRectRadii(
        &SkRect::MakeLTRB(
            value.rect.x(),
            value.rect.y(),
            value.rect.right(),
            value.rect.bottom(),
        ),
        &value.corner_radii.map(|radius| SkPoint {
            fX: radius.x(),
            fY: radius.y(),
        }),
    );
    result
}

pub(crate) fn color(value: Color4f, opacity: f32) -> SkColor4f {
    SkColor4f {
        fR: value.red,
        fG: value.green,
        fB: value.blue,
        fA: value.alpha * opacity,
    }
}

pub(crate) fn blend_mode(value: BlendMode) -> SkBlendMode {
    match value {
        BlendMode::kClear => SkBlendMode::kClear,
        BlendMode::kSrc => SkBlendMode::kSrc,
        BlendMode::kDst => SkBlendMode::kDst,
        BlendMode::kSrcOver => SkBlendMode::kSrcOver,
        BlendMode::kDstOver => SkBlendMode::kDstOver,
        BlendMode::kSrcIn => SkBlendMode::kSrcIn,
        BlendMode::kDstIn => SkBlendMode::kDstIn,
        BlendMode::kSrcOut => SkBlendMode::kSrcOut,
        BlendMode::kDstOut => SkBlendMode::kDstOut,
        BlendMode::kSrcATop => SkBlendMode::kSrcATop,
        BlendMode::kDstATop => SkBlendMode::kDstATop,
        BlendMode::kXor => SkBlendMode::kXor,
        BlendMode::kPlus => SkBlendMode::kPlus,
        BlendMode::kModulate => SkBlendMode::kModulate,
        BlendMode::kScreen => SkBlendMode::kScreen,
        BlendMode::kOverlay => SkBlendMode::kOverlay,
        BlendMode::kDarken => SkBlendMode::kDarken,
        BlendMode::kLighten => SkBlendMode::kLighten,
        BlendMode::kColorDodge => SkBlendMode::kColorDodge,
        BlendMode::kColorBurn => SkBlendMode::kColorBurn,
        BlendMode::kHardLight => SkBlendMode::kHardLight,
        BlendMode::kSoftLight => SkBlendMode::kSoftLight,
        BlendMode::kDifference => SkBlendMode::kDifference,
        BlendMode::kExclusion => SkBlendMode::kExclusion,
        BlendMode::kMultiply => SkBlendMode::kMultiply,
        BlendMode::kHue => SkBlendMode::kHue,
        BlendMode::kSaturation => SkBlendMode::kSaturation,
        BlendMode::kColor => SkBlendMode::kColor,
        BlendMode::kLuminosity => SkBlendMode::kLuminosity,
    }
}

/// The quad's device matrix, as SoftwareRenderer::DoDrawQuad builds it.
///
/// Source: components/viz/service/display/software_renderer.cc:290-297
///   contents_device_transform = quad_to_target_transform;
///   contents_device_transform.PostConcat(target_to_device_transform);
///   contents_device_transform.Flatten();
///   sk_device_matrix = gfx::TransformToFlattenedSkMatrix(...);
/// Source: ui/gfx/geometry/skia_conversions.cc:122-127 (drop row 2 and
/// column 2, keeping the perspective row 3).
///
/// `target_to_device_transform` is the translation by -`origin` (the current
/// pass backing's origin). PostConcat(T(-ox, -oy)) subtracts ox (oy) times
/// row 3 from row 0 (row 1), so perspective quads keep their projective
/// division. Flatten only clears row 2 and column 2, which the 3x3 conversion
/// drops anyway.
///
/// Returns None for a non-finite matrix: Chromium hands it to SkCanvas, whose
/// quickReject maps the draw bounds through it and rejects the non-finite
/// device rect (third_party/skia/src/core/SkCanvas.cpp:1575-1583), so the
/// quad draws nothing.
pub(crate) fn matrix(value: &gfx::Transform, origin: Rect) -> Option<SkMatrix> {
    let ox = origin.x() as f64;
    let oy = origin.y() as f64;
    let (p0, p1, p2) = (value.rc(3, 0), value.rc(3, 1), value.rc(3, 3));
    let fields = [
        value.rc(0, 0) - ox * p0,
        value.rc(0, 1) - ox * p1,
        value.rc(0, 3) - ox * p2,
        value.rc(1, 0) - oy * p0,
        value.rc(1, 1) - oy * p1,
        value.rc(1, 3) - oy * p2,
        p0,
        p1,
        p2,
    ];
    if !fields.iter().all(|field| (*field as f32).is_finite()) {
        return None;
    }
    Some(SkMatrix::MakeAll(
        fields[0] as f32,
        fields[1] as f32,
        fields[2] as f32,
        fields[3] as f32,
        fields[4] as f32,
        fields[5] as f32,
        fields[6] as f32,
        fields[7] as f32,
        fields[8] as f32,
    ))
}

/// Source: components/viz/service/display/renderer_utils.cc:16-24
/// (IsScaleAndIntegerTranslate, with SkScalarNearlyZero's 1/4096 tolerance).
pub(crate) fn is_scale_and_integer_translate(matrix: &SkMatrix) -> bool {
    const NEARLY_ZERO: f32 = 1.0 / 4096.0;
    let nearly_integer = |value: f32| (value - value.round()).abs() <= NEARLY_ZERO;
    nearly_integer(matrix.getTranslateX())
        && nearly_integer(matrix.getTranslateY())
        && matrix.getSkewX().abs() <= NEARLY_ZERO
        && matrix.getSkewY().abs() <= NEARLY_ZERO
        && matrix.rc(2, 0).abs() <= NEARLY_ZERO
        && matrix.rc(2, 1).abs() <= NEARLY_ZERO
        && (matrix.rc(2, 2) - 1.0).abs() <= NEARLY_ZERO
}

pub(crate) fn resource(
    input: &VizOutput,
    id: ResourceId,
) -> io::Result<Arc<dyn RasterResourceLease>> {
    input
        .Resource(id)
        .ok_or_else(|| io::Error::other("translated frame resource has no raster lease"))
}

pub(crate) fn image_info(
    width: i32,
    height: i32,
    format: SharedImageFormat,
) -> io::Result<SkImageInfo> {
    let (color_type, alpha_type) = if format == SinglePlaneFormat::RGBA_8888 {
        (
            SkColorType::kRGBA_8888_SkColorType,
            SkAlphaType::kPremul_SkAlphaType,
        )
    } else if format == SinglePlaneFormat::BGRA_8888 {
        (
            SkColorType::kBGRA_8888_SkColorType,
            SkAlphaType::kPremul_SkAlphaType,
        )
    } else if format == SinglePlaneFormat::BGRX_8888 {
        (
            SkColorType::kBGRA_8888_SkColorType,
            SkAlphaType::kOpaque_SkAlphaType,
        )
    } else {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("translated software renderer cannot sample {format:?}"),
        ));
    };
    Ok(SkImageInfo::MakeWithColorSpace(
        width, height, color_type, alpha_type, None,
    ))
}

// Source: components/viz/service/display/software_renderer.cc:440-492.
// Keep conversion independent from the Canvas. SkData takes ownership of
// the sampled allocation so SkImage needs no second full-frame copy.
pub(crate) fn video_image(
    sampler: &mut dyn IVideoSamplingEngine,
    lease: &dyn RasterResourceLease,
    output: Size,
) -> io::Result<Arc<dyn SkImage>> {
    if output.IsEmpty() {
        return Err(io::Error::other("translated video output size is empty"));
    }
    let row_bytes = (output.width() as usize)
        .checked_mul(4)
        .ok_or_else(|| io::Error::other("translated video stride overflow"))?;
    let required = row_bytes
        .checked_mul(output.height() as usize)
        .ok_or_else(|| io::Error::other("translated video byte count overflow"))?;
    let pixels = sampler.Sample(lease, output)?;
    if pixels.len() != required {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "sampled video pixels do not match the requested size",
        ));
    }
    let info = image_info(
        output.width(),
        output.height(),
        SinglePlaneFormat::RGBA_8888,
    )?;
    // The Vec owns the entire checked RGBA image. Moving its descriptor
    // keeps the pixel address stable. Only SkData can free it from here.
    let ptr = pixels.as_ptr();
    let context = Box::into_raw(Box::new(pixels)).cast();
    let data =
        unsafe { SkData::MakeWithProc(ptr, required, Some(release_owner::<Vec<u8>>), context) };
    unsafe { RasterFromData(&info, Some(data), row_bytes) }
        .ok_or_else(|| io::Error::other("translated immutable image allocation failed"))
}

// Each caller transfers exactly one Box<T> to SkData.
// Its last reference may be dropped on a different thread.
unsafe extern "C" fn release_owner<T: Send + 'static>(
    _: *const u8,
    context: *mut core::ffi::c_void,
) {
    unsafe { drop(Box::from_raw(context.cast::<T>())) }
}

pub(crate) fn lease_image(lease: Arc<dyn RasterResourceLease>) -> io::Result<Arc<dyn SkImage>> {
    let mapping = MapResourceForRead(lease.as_ref())?;
    let size = mapping.size();
    if size.width() <= 0 || size.height() <= 0 {
        return Err(io::Error::other("translated image has empty dimensions"));
    }
    let row_bytes = mapping.row_bytes();
    let required = row_bytes
        .checked_mul(size.height() as usize)
        .ok_or_else(|| io::Error::other("translated image byte count overflow"))?;
    let pixels = mapping.bytes();
    if row_bytes < size.width() as usize * 4 || pixels.len() < required {
        return Err(io::Error::other(
            "translated image pixels do not match their dimensions",
        ));
    }
    let info = image_info(size.width(), size.height(), mapping.format())?;
    // Preserve the resource's actual opacity in the SkImage metadata. Skia's
    // source sprite path uses this to select memcpy for SrcOver N32 tiles;
    // treating every RGBA/BGRA tile as translucent forces per-pixel blending.
    let info = if lease.is_opaque() {
        info.makeAlphaType(SkAlphaType::kOpaque_SkAlphaType)
    } else {
        info
    };
    let pixels = pixels.as_ptr();
    let length = mapping.bytes().len();
    drop(mapping);
    let context = Box::into_raw(Box::new(lease)).cast();
    let data = unsafe {
        SkData::MakeWithProc(
            pixels,
            length,
            Some(release_owner::<Arc<dyn RasterResourceLease>>),
            context,
        )
    };
    unsafe { RasterFromData(&info, Some(data), row_bytes) }
        .ok_or_else(|| io::Error::other("translated immutable image allocation failed"))
}

pub(crate) fn target_format(format: PixelFormat) -> TranslatedPixelFormat {
    match format {
        PixelFormat::Rgba8888 => TranslatedPixelFormat::Rgba8888,
        PixelFormat::Bgra8888 => TranslatedPixelFormat::Bgra8888,
        PixelFormat::Bgrx8888 => TranslatedPixelFormat::Bgrx8888,
    }
}

pub(crate) fn validate_target(input: &VizOutput, target: &RenderTarget) -> io::Result<()> {
    let output = input.OutputRect();
    let length = target
        .row_stride
        .checked_mul(target.height as usize)
        .filter(|length| {
            output == Rect::FromXYWH(0, 0, target.width as i32, target.height as i32)
                && target.row_stride >= target.width as usize
                && target.pixels.len() == *length
        })
        .ok_or_else(|| io::Error::other("aggregated frame does not match render target"))?;
    debug_assert_eq!(length, target.pixels.len());
    Ok(())
}

pub(crate) fn publish(
    input: &VizOutput,
    target: &mut RenderTarget,
    backings: &IdMap<PassId, PassBacking>,
    drawn_damage: &IdMap<PassId, Rect>,
) -> io::Result<()> {
    let frame = input.Frame();
    let full_bounds = Rect::FromXYWH(0, 0, target.width as i32, target.height as i32);
    let root_passes: Vec<_> = frame
        .RenderPasses()
        .iter()
        .filter_map(|pass| {
            input
                .RootDestination(pass.RenderPassId())
                .map(|destination| (pass, destination))
        })
        .collect();
    // The intermediate roots are complete images. Translate pass-local
    // damage into output space and repair any lost framebuffer pixels under
    // each plane (direct_renderer.cc:1146-1158).
    let mut repair = target.framebuffer_damage;
    repair.Intersect(full_bounds);
    // Recompose all planes intersecting a change, including unchanged planes
    // above it. Blending just a changed translucent plane over its own prior
    // pixels would accumulate color on every frame.
    let mut repaint = repair;
    for (pass, destination) in &root_passes {
        let destination = *destination;
        let source = pass.OutputRect();
        let drawn = drawn_damage
            .get(&pass.RenderPassId())
            .copied()
            .unwrap_or_default();
        let mut damage = if drawn.IsEmpty() {
            Rect::default()
        } else if source.width() == destination.width() && source.height() == destination.height() {
            Rect::FromXYWH(
                destination
                    .x()
                    .saturating_add(drawn.x().saturating_sub(source.x())),
                destination
                    .y()
                    .saturating_add(drawn.y().saturating_sub(source.y())),
                drawn.width(),
                drawn.height(),
            )
        } else {
            destination
        };
        damage.Intersect(destination);
        repaint.Union(damage);
    }
    repaint.Intersect(full_bounds);
    if repaint.IsEmpty() {
        return Ok(());
    }
    let damage_for = |destination: Rect| {
        let mut damage = repaint;
        damage.Intersect(destination);
        damage
    };
    // Restore the background in gaps and below transparent root planes.
    let clear = if root_passes
        .iter()
        .any(|(pass, _)| pass.has_transparent_background)
    {
        repaint
    } else {
        repair
    };
    for y in clear.y()..clear.bottom() {
        let start = y as usize * target.row_stride + clear.x() as usize;
        target.pixels[start..start + clear.width() as usize].fill(u32::MAX);
    }
    // Unscaled opaque planes can use a row copy or a red/blue swizzle
    // without building an intermediate SkImage for the complete plane.
    let direct_roots = matches!(target.format, PixelFormat::Bgra8888 | PixelFormat::Rgba8888)
        && root_passes.iter().all(|(pass, destination)| {
            let source = pass.OutputRect();
            let Some(backing) = backings.get(&pass.RenderPassId()) else {
                return false;
            };
            !pass.has_transparent_background
                && source.width() == destination.width()
                && source.height() == destination.height()
                && backing.rect.width() >= source.width()
                && backing.rect.height() >= source.height()
                && backing.drawn_rect.width() == source.width()
                && backing.drawn_rect.height() == source.height()
        });
    if direct_roots {
        for (pass, destination) in &root_passes {
            let damage = damage_for(*destination);
            if damage.IsEmpty() {
                continue;
            }
            let backing = backings
                .get(&pass.RenderPassId())
                .expect("direct root backing checked above");
            let source_x = damage.x().saturating_sub(destination.x()) as usize;
            let source_y = damage.y().saturating_sub(destination.y()) as usize;
            let row_pixels = damage.width() as usize;
            for row in 0..damage.height() as usize {
                let source_start = (source_y + row) * backing.rect.width() as usize + source_x;
                let target_start =
                    (damage.y() as usize + row) * target.row_stride + damage.x() as usize;
                let src = &backing.pixels[source_start..source_start + row_pixels];
                let dst = &mut target.pixels[target_start..target_start + row_pixels];
                if target_format(target.format) == TranslatedPixelFormat::N32 {
                    dst.copy_from_slice(src);
                } else if !crate::swizzle_bgra_to_rgba(src, bytemuck::cast_slice_mut(dst)) {
                    return Err(io::Error::other("invalid RGBA output row"));
                }
            }
        }
        return Ok(());
    }
    let format = target_format(target.format);
    let row_bytes = target
        .row_stride
        .checked_mul(4)
        .ok_or_else(|| io::Error::other("translated target row byte overflow"))?;
    let pixels = bytemuck::cast_slice_mut(target.pixels.as_mut_slice());
    let mut output = RasterTarget::new(
        pixels,
        target.width as i32,
        target.height as i32,
        row_bytes,
        format,
        None,
    )
    .map_err(|error| raster_error("translated host target creation failed", error))?;
    for (pass, destination) in root_passes {
        let backing = backings
            .get(&pass.RenderPassId())
            .ok_or_else(|| io::Error::other("completed translated root pass is unavailable"))?;
        let damage = damage_for(destination);
        if damage.IsEmpty() {
            continue;
        }
        if backing.drawn_rect.IsEmpty() {
            return Err(io::Error::other(
                "translated root pass has no completed drawn rectangle",
            ));
        }
        let image = backing.image()?;
        let source = SkRect::MakeLTRB(
            0.,
            0.,
            backing.drawn_rect.width() as f32,
            backing.drawn_rect.height() as f32,
        );
        output.save();
        output.clip_rect(&rect(damage), SkClipOp::kIntersect, false);
        let mut paint = SkPaint::default();
        paint.setBlendMode(if pass.has_transparent_background {
            SkBlendMode::kSrcOver
        } else {
            SkBlendMode::kSrc
        });
        paint.setAntiAlias(false);
        let sampling = if destination.width() == backing.drawn_rect.width()
            && destination.height() == backing.drawn_rect.height()
        {
            SkSamplingOptions::with_filter(SkFilterMode::kNearest)
        } else {
            SkSamplingOptions::with_filter(SkFilterMode::kLinear)
        };
        unsafe {
            output.draw_image_rect(
                &image,
                Some(&source),
                &rect(destination),
                &sampling,
                Some(&paint),
                SrcRectConstraint::kStrict_SrcRectConstraint,
            )
        }
        .map_err(|error| raster_error("translated root publication failed", error))?;
        output
            .restore()
            .map_err(|error| raster_error("translated root publication restore failed", error))?;
    }
    output
        .finish()
        .map_err(|error| raster_error("translated host target finish failed", error))
}
