//! Canvas2D's resource provider playback: the recorder's Canvas2DOps (the cc
//! PaintOps Blink's Canvas2DRecorderContext records into its
//! MemoryManagedPaintRecorder) replayed into the canvas's CPU resource
//! through the translated SkCanvas, as CanvasResourceProvider::
//! RasterRecord plays the flushed PaintRecord into its SkSurface
//! (platform/graphics/canvas_resource_provider.cc). The paint conversion is
//! CanvasRenderingContext2DState::GetFlags' cc::PaintFlags as
//! cc::PaintFlags::ToSkPaint builds them (cc/paint/paint_flags.cc), with the
//! shadow draw looper of draw_looper_builder.cc.
//!
//! It also holds the default image-paint receiver of drawElementImage. It
//! borrows finalized PAC lists and applies GetCanvasSnapshot's captured map
//! during recursive playback. Chromium base_rendering_context_2d.cc:1496-1568;
//! local_frame_view.cc:222-246, paint_artifact_compositor.cc:63-81,142-164.
use crate::FontRenderSettings;
use crate::{
    commands::{self as command, DrawCommand},
    replay::{raster_error, TranslatedCanvas, TypefaceCache},
};
use canvas::canvas_gradient::{CanvasGradientKind, CanvasGradientShader};
use canvas::canvas_pattern::{Canvas2DImage, Canvas2DImageAlpha, CanvasPatternShader};
use canvas::canvas_rendering_context_2d_state as state2d;
use canvas::canvas_style::CanvasColor;
use canvas::draw_element_image::ElementImageDraw;
use canvas::{canvas_2d::*, child_paint_record::*};
use cc_paint::{
    canvas_child_record::CanvasChildRecordReplay, CpuDecodedImageLease, CpuImageProvider,
};
use cc_paint::{CpuDrawImage, CpuFilterQuality, CpuPaintRecord, CpuScopedRasterResult};
use cc_paint::{CpuPaintCanvas, RasterPlaybackParams};
use gfx::geometry::Size;
use gfx::geometry::{SizeF, Vector2dF};
use skia::{
    include::core::{
        SkAlphaType::SkAlphaType,
        SkColorType::SkColorType,
        SkSamplingOptions::{SkCubicResampler, SkSamplingOptions},
    },
    raster_target::{PixelFormat, RasterTarget},
    src::core::{
        SkCanvas::SrcRectConstraint, SkConvertPixels::SkConvertPixels, SkFont::SkFont,
        SkImageInfo::SkImageInfo, SkPaint::SkPaint, SkPixmap::SkPixmap, SkPoint::SkPoint,
        SkRect::SkRect, SkTextBlob::SkTextBlobBuilder,
    },
};
use skia::{
    include::core::{
        SkClipOp::SkClipOp,
        SkSamplingOptions::{SkFilterMode, SkMipmapMode},
        SkTileMode::SkTileMode,
    },
    include::effects::SkGradient::{
        ColorSpace as GradientColorSpace, Colors as GradientColors, HueMethod as GradientHueMethod,
        InPremul as GradientInPremul, Interpolation as GradientInterpolation, SkGradient,
    },
    src::core::{
        SkBlendMode::SkBlendMode,
        SkColor::SkColor4f,
        SkM44::SkM44,
        SkMatrix::SkMatrix,
        SkPaint::{Cap, Join, Style},
    },
    src::shaders::SkEmptyShader::Empty as EmptyShader,
};
use std::collections::BTreeMap;
use std::{io, sync::Arc};
use viz_common::shared_image_format::{SharedImageFormat, SinglePlaneFormat};

pub struct Canvas2DRasterBackendFactory {
    font_render_settings: FontRenderSettings,
}
impl Canvas2DRasterBackendFactory {
    /// The system text rendering settings element-image replay uses.
    pub fn new(font_render_settings: FontRenderSettings) -> Self {
        Self {
            font_render_settings,
        }
    }
}
struct Canvas2DRasterBackend {
    width: u32,
    height: u32,
    alpha: bool,
    /// Premultiplied RGBA8, tightly packed.
    pixels: Vec<u8>,
    font_render_settings: FontRenderSettings,
    /// The canvas text typefaces (the FontCache's SkTypefaces Blink's
    /// PlainTextPainter draws with), kept across playbacks.
    typeface_cache: TypefaceCache,
}
impl Canvas2DBackendFactory for Canvas2DRasterBackendFactory {
    fn Create(&self, width: u32, height: u32, alpha: bool) -> Option<Box<dyn Canvas2DBackend>> {
        let mut backend = Canvas2DRasterBackend {
            width: 0,
            height: 0,
            alpha,
            pixels: Vec::new(),
            font_render_settings: self.font_render_settings,
            typeface_cache: TypefaceCache::default(),
        };
        backend.Reshape(width, height).ok()?;
        Some(Box::new(backend))
    }
}
impl Canvas2DBackend for Canvas2DRasterBackend {
    fn Reshape(&mut self, width: u32, height: u32) -> io::Result<()> {
        i32::try_from(width)
            .and_then(|_| i32::try_from(height))
            .map_err(|_| io::Error::other("Canvas2D dimensions exceed Skia limits"))?;
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| io::Error::other("Canvas2D allocation overflow"))?;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(len).map_err(io::Error::other)?;
        pixels.resize(len, 0);
        if !self.alpha {
            for pixel in pixels.chunks_exact_mut(4) {
                pixel[3] = 255;
            }
        }
        self.width = width;
        self.height = height;
        self.pixels = pixels;
        Ok(())
    }
    fn Playback(&mut self, ops: &[Canvas2DOp]) -> io::Result<()> {
        if ops.is_empty() || self.width == 0 || self.height == 0 {
            return Ok(());
        }
        let font_render_settings = self.font_render_settings;
        let typeface_cache = &self.typeface_cache;
        let mut target = RasterTarget::new(
            &mut self.pixels,
            self.width as i32,
            self.height as i32,
            self.width as usize * 4,
            PixelFormat::Rgba8888,
            None,
        )
        .map_err(|e| raster_error("Canvas2D target failed", e))?;
        let mut result = Ok(());
        for op in ops {
            result = replay_op(op, &mut target, typeface_cache, font_render_settings);
            if result.is_err() {
                break;
            }
        }
        let finish = target
            .finish()
            .map_err(|e| raster_error("Canvas2D target completion failed", e));
        result.and(finish)
    }
    fn Snapshot(&self) -> Option<canvas::CanvasPixelSnapshot> {
        (self.width != 0 && self.height != 0).then(|| canvas::CanvasPixelSnapshot {
            width: self.width,
            height: self.height,
            row_bytes: self.width as usize * 4,
            pixels: self.pixels.clone(),
        })
    }
    /// CanvasResourceProvider::ReadPixels -> SkSurface::readPixels into an
    /// unpremultiplied N32 image info (BaseRenderingContext2D::getImageData):
    /// the part of the rect outside the resource stays transparent black.
    fn ReadPixels(&mut self, x: i32, y: i32, width: u32, height: u32) -> Option<Vec<u8>> {
        let len = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        let mut output = Vec::new();
        output.try_reserve_exact(len).ok()?;
        output.resize(len, 0);
        let (x, y) = (i64::from(x), i64::from(y));
        let left = x.max(0);
        let top = y.max(0);
        let right = (x + i64::from(width)).min(i64::from(self.width));
        let bottom = (y + i64::from(height)).min(i64::from(self.height));
        if right <= left || bottom <= top {
            return Some(output);
        }
        let (copy_width, copy_height) = ((right - left) as i32, (bottom - top) as i32);
        let source_info = SkImageInfo::MakeWithColorSpace(
            copy_width,
            copy_height,
            SkColorType::kRGBA_8888_SkColorType,
            SkAlphaType::kPremul_SkAlphaType,
            None,
        );
        let target_info = SkImageInfo::MakeWithColorSpace(
            copy_width,
            copy_height,
            SkColorType::kRGBA_8888_SkColorType,
            SkAlphaType::kUnpremul_SkAlphaType,
            None,
        );
        let source_row_bytes = self.width as usize * 4;
        let target_row_bytes = width as usize * 4;
        let source_offset = (top as usize * self.width as usize + left as usize) * 4;
        let target_offset = ((top - y) as usize * width as usize + (left - x) as usize) * 4;
        let converted = unsafe {
            SkConvertPixels(
                &target_info,
                output.as_mut_ptr().add(target_offset),
                target_row_bytes,
                &source_info,
                self.pixels.as_ptr().add(source_offset),
                source_row_bytes,
            )
        }
        .ok()?;
        converted.then_some(output)
    }
    /// CanvasResourceProvider::WritePixels (BaseRenderingContext2D::
    /// PutByteArray): the unpremultiplied rows replace the rect, bypassing
    /// matrix, clip, alpha and compositing.
    fn WritePixels(
        &mut self,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> io::Result<()> {
        let right = i64::from(x) + i64::from(width);
        let bottom = i64::from(y) + i64::from(height);
        if x < 0
            || y < 0
            || right > i64::from(self.width)
            || bottom > i64::from(self.height)
            || pixels.len() < width as usize * height as usize * 4
        {
            return Err(io::Error::other("Canvas2D putImageData rect outside the resource"));
        }
        if width == 0 || height == 0 {
            return Ok(());
        }
        let source_info = SkImageInfo::MakeWithColorSpace(
            width as i32,
            height as i32,
            SkColorType::kRGBA_8888_SkColorType,
            SkAlphaType::kUnpremul_SkAlphaType,
            None,
        );
        let target_info = SkImageInfo::MakeWithColorSpace(
            width as i32,
            height as i32,
            SkColorType::kRGBA_8888_SkColorType,
            SkAlphaType::kPremul_SkAlphaType,
            None,
        );
        let target_offset = (y as usize * self.width as usize + x as usize) * 4;
        let converted = unsafe {
            SkConvertPixels(
                &target_info,
                self.pixels.as_mut_ptr().add(target_offset),
                self.width as usize * 4,
                &source_info,
                pixels.as_ptr(),
                width as usize * 4,
            )
        }
        .map_err(|e| raster_error("Canvas2D putImageData conversion failed", e))?;
        if !converted {
            return Err(io::Error::other("Canvas2D putImageData conversion rejected"));
        }
        if !self.alpha {
            // An opaque resource keeps opaque pixels.
            for row in 0..height as usize {
                let start = target_offset + row * self.width as usize * 4;
                for pixel in self.pixels[start..start + width as usize * 4].chunks_exact_mut(4) {
                    pixel[3] = 255;
                }
            }
        }
        Ok(())
    }
}

/// WebCoreCompositeToSkiaComposite (platform/graphics/skia/skia_utils.cc).
fn sk_blend_mode(mode: state2d::Canvas2DBlendMode) -> SkBlendMode {
    use state2d::Canvas2DBlendMode as M;
    match mode {
        M::Clear => SkBlendMode::kClear,
        M::Src => SkBlendMode::kSrc,
        M::SrcOver => SkBlendMode::kSrcOver,
        M::SrcIn => SkBlendMode::kSrcIn,
        M::SrcOut => SkBlendMode::kSrcOut,
        M::SrcATop => SkBlendMode::kSrcATop,
        M::DstOver => SkBlendMode::kDstOver,
        M::DstIn => SkBlendMode::kDstIn,
        M::DstOut => SkBlendMode::kDstOut,
        M::DstATop => SkBlendMode::kDstATop,
        M::Xor => SkBlendMode::kXor,
        M::Plus => SkBlendMode::kPlus,
        M::Multiply => SkBlendMode::kMultiply,
        M::Screen => SkBlendMode::kScreen,
        M::Overlay => SkBlendMode::kOverlay,
        M::Darken => SkBlendMode::kDarken,
        M::Lighten => SkBlendMode::kLighten,
        M::ColorDodge => SkBlendMode::kColorDodge,
        M::ColorBurn => SkBlendMode::kColorBurn,
        M::HardLight => SkBlendMode::kHardLight,
        M::SoftLight => SkBlendMode::kSoftLight,
        M::Difference => SkBlendMode::kDifference,
        M::Exclusion => SkBlendMode::kExclusion,
        M::Hue => SkBlendMode::kHue,
        M::Saturation => SkBlendMode::kSaturation,
        M::Color => SkBlendMode::kColor,
        M::Luminosity => SkBlendMode::kLuminosity,
    }
}

/// cc::PaintFlags::FilterQuality -> SkSamplingOptions
/// (cc/paint/paint_flags.cc PaintFlags::FilterQualityToSkSamplingOptions):
/// none nearest, low linear, medium linear + linear mipmaps, high cubic
/// Mitchell. imageSmoothingEnabled = false is kNone.
fn sk_sampling(quality: Option<state2d::ImageSmoothingQuality>) -> SkSamplingOptions {
    use state2d::ImageSmoothingQuality as Q;
    match quality {
        None => SkSamplingOptions::with_filter(SkFilterMode::kNearest),
        Some(Q::Low) => SkSamplingOptions::with_filter(SkFilterMode::kLinear),
        Some(Q::Medium) => {
            SkSamplingOptions::with_filter_mipmap(SkFilterMode::kLinear, SkMipmapMode::kLinear)
        }
        Some(Q::High) => SkSamplingOptions::with_cubic(SkCubicResampler::Mitchell()),
    }
}

fn sk_color4f(color: CanvasColor, alpha: f32) -> SkColor4f {
    SkColor4f {
        fR: color.red,
        fG: color.green,
        fB: color.blue,
        fA: color.alpha * alpha,
    }
}

fn sk_rect(rect: &gfx::RectF) -> SkRect {
    SkRect::MakeXYWH(rect.x(), rect.y(), rect.width(), rect.height())
}

/// The canvas image frame as an SkImage over its shared pixels (Blink's
/// StaticBitmapImage::PaintImageForCurrentFrame). The pixels outlive the
/// draw: the op owns the frame's `Arc`.
fn sk_image(image: &Canvas2DImage) -> io::Result<Arc<dyn skia::src::image::SkImage::SkImage>> {
    let info = SkImageInfo::Make(
        image.width as i32,
        image.height as i32,
        SkColorType::kRGBA_8888_SkColorType,
        match image.alpha {
            Canvas2DImageAlpha::Premultiplied => SkAlphaType::kPremul_SkAlphaType,
            Canvas2DImageAlpha::Unpremultiplied => SkAlphaType::kUnpremul_SkAlphaType,
        },
    );
    let pixmap = SkPixmap::new(&info, image.pixels.as_ptr(), image.width as usize * 4);
    unsafe {
        skia::src::image::SkImage_RasterFactories::RasterFromPixmap(
            &pixmap,
            None,
            std::ptr::null_mut(),
        )
    }
    .ok_or_else(|| io::Error::other("Canvas2D image frame failed"))
}

/// Gradient::CreateShader for a CanvasGradient (platform/graphics/
/// gradient.cc): Gradient::FillSkiaStops pads the stop list to [0, 1] with
/// the end colours, the colours interpolate unpremultiplied
/// (Gradient::ColorInterpolation::kUnpremultiplied, canvas_gradient.cc),
/// pad spread is SkTileMode::kClamp and a conic gradient is a sweep from 0
/// to 360 degrees rotated about its centre.
fn sk_gradient_shader(
    shader: &CanvasGradientShader,
) -> io::Result<Arc<dyn skia::src::shaders::SkShader::SkShader>> {
    if shader.stops.is_empty() {
        // No stops: transparent black (Gradient with no colour stops).
        return Ok(EmptyShader());
    }
    let mut colors = Vec::with_capacity(shader.stops.len() + 2);
    let mut positions = Vec::with_capacity(shader.stops.len() + 2);
    let first = shader.stops[0];
    let last = shader.stops[shader.stops.len() - 1];
    if first.offset != 0.0 {
        colors.push(sk_color4f(first.color, 1.0));
        positions.push(0.0);
    }
    for stop in &shader.stops {
        colors.push(sk_color4f(stop.color, 1.0));
        positions.push(stop.offset);
    }
    if last.offset != 1.0 || colors.len() == 1 {
        colors.push(sk_color4f(last.color, 1.0));
        positions.push(1.0);
    }
    let colors = GradientColors::new(&colors, &positions, SkTileMode::kClamp, None);
    let gradient = SkGradient::new(
        colors,
        GradientInterpolation {
            fInPremul: GradientInPremul::kNo,
            fColorSpace: GradientColorSpace::kDestination,
            fHueMethod: GradientHueMethod::kShorter,
        },
    );
    let point = |x: f32, y: f32| SkPoint { fX: x, fY: y };
    let result = match shader.kind {
        CanvasGradientKind::Linear { x0, y0, x1, y1 } => {
            skia::include::effects::SkGradient::LinearGradient(
                Some(&[point(x0, y0), point(x1, y1)]),
                &gradient,
                None,
            )
        }
        CanvasGradientKind::Radial { x0, y0, r0, x1, y1, r1 } => {
            skia::include::effects::SkGradient::TwoPointConicalGradient(
                point(x0, y0),
                r0,
                point(x1, y1),
                r1,
                &gradient,
                None,
            )
        }
        CanvasGradientKind::Conic { x, y, rotation_degrees } => {
            // ConicGradient::CreateShader: local matrix preRotate(rotation,
            // center).
            let mut matrix = SkMatrix::Translate(-x, -y);
            matrix.postConcat(&SkMatrix::RotateDeg(rotation_degrees));
            matrix.postConcat(&SkMatrix::Translate(x, y));
            skia::include::effects::SkGradient::SweepGradient(
                point(x, y),
                0.,
                360.,
                &gradient,
                Some(&matrix),
            )
        }
    };
    // A degenerate geometry is an empty shader in Skia's factories.
    Ok(result.unwrap_or_else(EmptyShader))
}

/// Pattern::ApplyToFlags (platform/graphics/image_pattern.cc): an image
/// shader repeating in each repeat direction and decal otherwise, with the
/// pattern transform as its local matrix.
fn sk_pattern_shader(
    shader: &CanvasPatternShader,
    sampling: &SkSamplingOptions,
) -> io::Result<Arc<dyn skia::src::shaders::SkShader::SkShader>> {
    let image = sk_image(&shader.image)?;
    let tile = |repeat: bool| if repeat { SkTileMode::kRepeat } else { SkTileMode::kDecal };
    let matrix = canvas::path_builder::AffineTransformToSkMatrix(&shader.transform);
    Ok(image
        .makeShader(
            tile(shader.repeat.RepeatX()),
            tile(shader.repeat.RepeatY()),
            sampling,
            Some(&matrix),
        )
        .unwrap_or_else(EmptyShader))
}

/// CanvasRenderingContext2DState::GetFlags' foreground cc::PaintFlags as
/// ToSkPaint builds them.
fn sk_paint(paint: &Canvas2DPaint) -> io::Result<SkPaint> {
    let mut sk = SkPaint::default();
    sk.setAntiAlias(paint.anti_alias);
    sk.setStyle(match paint.style {
        Canvas2DPaintStyle::Fill => Style::kFill_Style,
        Canvas2DPaintStyle::Stroke => Style::kStroke_Style,
    });
    match &paint.shader {
        Some(Canvas2DShader::Color(color)) => {
            sk.setColor4f(&sk_color4f(*color, paint.global_alpha), None);
        }
        Some(Canvas2DShader::Gradient(gradient)) => {
            sk.setShader(Some(sk_gradient_shader(gradient)?));
            sk.setAlphaf(paint.global_alpha);
            // Gradient::ApplyToFlags dithers.
            sk.setDither(true);
        }
        Some(Canvas2DShader::Pattern(pattern)) => {
            sk.setShader(Some(sk_pattern_shader(pattern, &sk_sampling(paint.image_smoothing))?));
            sk.setAlphaf(paint.global_alpha);
        }
        // Image paint: the image is the source; the paint carries alpha.
        None => sk.setAlphaf(paint.global_alpha),
    }
    if let Some(stroke) = &paint.stroke {
        sk.setStrokeWidth(stroke.width);
        sk.setStrokeMiter(stroke.miter_limit);
        sk.setStrokeCap(match stroke.cap {
            state2d::LineCap::Butt => Cap::kButt_Cap,
            state2d::LineCap::Round => Cap::kRound_Cap,
            state2d::LineCap::Square => Cap::kSquare_Cap,
        });
        sk.setStrokeJoin(match stroke.join {
            state2d::LineJoin::Miter => Join::kMiter_Join,
            state2d::LineJoin::Round => Join::kRound_Join,
            state2d::LineJoin::Bevel => Join::kBevel_Join,
        });
        // CanvasRenderingContext2DState::UpdateLineDash: a DashPathEffect for
        // a non-empty list (Skia makes none for an all-zero list).
        if !stroke.dash.is_empty() && stroke.dash.iter().sum::<f32>() > 0.0 {
            sk.setPathEffect(skia::src::effects::SkDashPathEffect::Make(
                &stroke.dash,
                stroke.dash_offset,
            ));
        }
    }
    sk.setBlendMode(sk_blend_mode(paint.blend_mode));
    Ok(sk)
}

/// The paint's draw looper (draw_looper_builder.cc,
/// CanvasRenderingContext2DState::ShadowAndForegroundDrawLooper /
/// ShadowOnlyDrawLooper): AddShadow(offset, sigma, color,
/// kShadowIgnoresTransforms, kShadowRespectsAlpha) draws the content once
/// more with the shadow colour (SkColorFilters::Blend(color, kSrcIn), so the
/// drawn coverage and the paint's alpha scale the shadow colour's alpha), a
/// non-CTM-respecting blur mask filter, translated by the offset in device
/// space; AddUnmodifiedContent then draws the foreground.
fn draw_with_looper(
    target: &mut RasterTarget<'_>,
    paint: &Canvas2DPaint,
    foreground: &SkPaint,
    draw: &mut dyn FnMut(&mut RasterTarget<'_>, &SkPaint) -> io::Result<()>,
) -> io::Result<()> {
    if let Some(shadow) = paint.shadow {
        let mut shadow_paint = foreground.clone();
        shadow_paint.setColorFilter(
            skia::src::effects::colorfilters::SkBlendModeColorFilter::Blend(
                &sk_color4f(shadow.color, 1.0),
                None,
                SkBlendMode::kSrcIn,
            ),
        );
        if shadow.blur_sigma > 0.0 {
            shadow_paint.setMaskFilter(skia::src::core::SkBlurMaskFilterImpl::MakeBlur(
                skia::include::core::SkBlurTypes::SkBlurStyle::kNormal_SkBlurStyle,
                shadow.blur_sigma,
                false,
            ));
        }
        let mut matrix = target.local_to_device().asM33();
        matrix.postConcat(&SkMatrix::Translate(shadow.offset_x, shadow.offset_y));
        let count = target.save();
        target.set_matrix(&matrix);
        let result = draw(target, &shadow_paint);
        let restore = target
            .restore_to_count(count)
            .map_err(|e| raster_error("Canvas2D shadow restore failed", e));
        result.and(restore)?;
    }
    if paint.shadow_mode == Canvas2DShadowMode::ShadowOnly {
        return Ok(());
    }
    draw(target, foreground)
}

/// PlainTextPainter's draw (plain_text_painter.cc DrawWithBidiReorder): one
/// SkTextBlob per glyph run at `origin`, shared with link drag labels.
pub(super) fn draw_plain_text(
    target: &mut RasterTarget<'_>,
    cache: &TypefaceCache,
    text: &font_engine::embedder::PlainTextPaint,
    origin: (f32, f32),
    paint: &SkPaint,
) -> io::Result<()> {
    if text.skip_drawing {
        return Ok(());
    }
    for run in &text.runs {
        if run.glyphs.is_empty() {
            continue;
        }
        let variations = run
            .variations
            .iter()
            .map(|v| command::FontVariation {
                tag: v.tag,
                value: v.value,
            })
            .collect::<Vec<_>>();
        let face = command::FontFace {
            family: &run.face.family,
            resolved_family: &run.face.resolved_family,
            weight: run.face.weight,
            italic: run.face.italic,
            bytes: &run.face.bytes,
            bytes_owner: Some(Arc::new(run.face.bytes.clone())),
            face_index: run.face.face_index,
            variations: variations.clone(),
        };
        let item = DrawCommand {
            font_size: run.size as f64,
            font_variations: variations,
            synthetic_bold: run.synthetic_bold,
            synthetic_italic: run.synthetic_italic,
            ..Default::default()
        };
        let typeface = cache.GetOrCreate(&item, &face)?;
        let mut font = SkFont::with_size(Some(typeface), run.size);
        font.setEmbolden(run.synthetic_bold);
        font.setSkewX(if run.synthetic_italic { -0.25 } else { 0. });
        let count = i32::try_from(run.glyphs.len())
            .map_err(|_| io::Error::other("plain text glyph count"))?;
        let mut builder = SkTextBlobBuilder::new();
        unsafe {
            let b = builder.allocRunPos(&font, count, None);
            for (i, glyph) in run.glyphs.iter().enumerate() {
                *b.glyphs.add(i) = glyph.id;
                *b.points().add(i) = SkPoint {
                    fX: glyph.x,
                    fY: glyph.y,
                };
            }
        }
        let blob = unsafe { builder.make() };
        unsafe {
            target.draw_text_blob(
                &blob,
                SkPoint {
                    fX: origin.0,
                    fY: origin.1,
                },
                paint,
            )
        }
        .map_err(|e| raster_error("plain text draw failed", e))?;
    }
    Ok(())
}

/// One recorded op on the resource's canvas.
fn replay_op(
    op: &Canvas2DOp,
    target: &mut RasterTarget<'_>,
    cache: &TypefaceCache,
    font_render_settings: FontRenderSettings,
) -> io::Result<()> {
    match op {
        Canvas2DOp::Save => {
            target.save();
            Ok(())
        }
        Canvas2DOp::Restore => target
            .restore()
            .map_err(|e| raster_error("Canvas2D restore failed", e)),
        Canvas2DOp::SetMatrix(transform) => {
            target.set_matrix(&canvas::path_builder::AffineTransformToSkMatrix(transform));
            Ok(())
        }
        Canvas2DOp::ClipPath { path, anti_alias } => {
            target.clip_path(path.GetSkPath(), SkClipOp::kIntersect, *anti_alias);
            Ok(())
        }
        Canvas2DOp::SaveLayer { blend_mode } => {
            let mut paint = SkPaint::default();
            paint.setBlendMode(sk_blend_mode(*blend_mode));
            target
                .save_layer(None, Some(&paint))
                .map(|_| ())
                .map_err(|e| raster_error("Canvas2D layer failed", e))
        }
        // SkCanvas::clear: kSrc over the clip, ignoring the matrix.
        Canvas2DOp::Clear(color) => target
            .clear(color.ToSkColor())
            .map_err(|e| raster_error("Canvas2D clear failed", e)),
        Canvas2DOp::DrawRect { rect, paint } => {
            let foreground = sk_paint(paint)?;
            let rect = sk_rect(rect);
            draw_with_looper(target, paint, &foreground, &mut |target, sk| unsafe {
                target
                    .draw_rect(&rect, sk)
                    .map_err(|e| raster_error("Canvas2D rect draw failed", e))
            })
        }
        Canvas2DOp::DrawPath { path, paint } => {
            let foreground = sk_paint(paint)?;
            draw_with_looper(target, paint, &foreground, &mut |target, sk| unsafe {
                target
                    .draw_path(path.GetSkPath(), sk)
                    .map_err(|e| raster_error("Canvas2D path draw failed", e))
            })
        }
        Canvas2DOp::DrawImageRect { image, src, dst, paint } => {
            let foreground = sk_paint(paint)?;
            let sk_image = sk_image(image)?;
            let sampling = sk_sampling(paint.image_smoothing);
            let (src, dst) = (sk_rect(src), sk_rect(dst));
            draw_with_looper(target, paint, &foreground, &mut |target, sk| unsafe {
                target
                    .draw_image_rect(
                        &sk_image,
                        Some(&src),
                        &dst,
                        &sampling,
                        Some(sk),
                        SrcRectConstraint::kFast_SrcRectConstraint,
                    )
                    .map_err(|e| raster_error("Canvas2D image draw failed", e))
            })
        }
        Canvas2DOp::DrawText {
            origin,
            scale_x,
            text,
            paint,
        } => {
            let foreground = sk_paint(paint)?;
            let count = target.save();
            let origin = match scale_x {
                // DrawTextInternal's maxWidth: translate to the origin and
                // compress horizontally.
                Some(scale_x) => {
                    target.translate(origin.x(), origin.y());
                    target.scale(*scale_x, 1.);
                    (0., 0.)
                }
                None => (origin.x(), origin.y()),
            };
            let result = draw_with_looper(target, paint, &foreground, &mut |target, sk| {
                draw_plain_text(target, cache, text, origin, sk)
            });
            let restore = target
                .restore_to_count(count)
                .map_err(|e| raster_error("Canvas2D text restore failed", e));
            result.and(restore)
        }
        Canvas2DOp::DrawElementImage {
            transform,
            global_alpha,
            draw,
        } => replay_element(transform, *global_alpha, draw, target, font_render_settings),
    }
}

struct ImageLease {
    pixels: Arc<image_resource::PixelBuffer>,
    size: Size,
    format: SharedImageFormat,
    quality: CpuFilterQuality,
}
impl CpuDecodedImageLease for ImageLease {
    fn size(&self) -> Size {
        self.size
    }
    fn format(&self) -> &SharedImageFormat {
        &self.format
    }
    fn row_bytes(&self) -> usize {
        self.size.width() as usize * 4
    }
    fn pixels(&self) -> &[u8] {
        &self.pixels
    }
    fn scale_adjustment(&self) -> SizeF {
        SizeF::new(1., 1.)
    }
    fn src_rect_offset(&self) -> Vector2dF {
        Vector2dF::default()
    }
    fn filter_quality(&self) -> CpuFilterQuality {
        self.quality
    }
}
pub(super) struct CanvasImageProvider<'a> {
    pub(super) frames: Option<&'a BTreeMap<i32, usize>>,
    pub(super) error: Option<io::Error>,
    pub(super) values: Arc<dyn cc_paint::CpuPaintValueServices>,
}
impl CpuImageProvider for CanvasImageProvider<'_> {
    fn GetRasterContent(&mut self, image: &CpuDrawImage) -> CpuScopedRasterResult {
        if let Some(record) = image.image.0.GetPaintRecord() {
            return CpuScopedRasterResult::Record(CpuPaintRecord::from_source(
                record.record,
                self.values.clone(),
            ));
        }
        let frame = self
            .frames
            .and_then(|frames| frames.get(&image.image.0.stable_id().0))
            .copied()
            .unwrap_or(image.frame_index);
        match image.image.0.GetSwSkImage(frame) {
            Ok(pixels) => CpuScopedRasterResult::Decoded(Box::new(ImageLease {
                pixels,
                size: image.image.0.size(),
                quality: image.filter_quality,
                format: SinglePlaneFormat::BGRA_8888.into(),
            })),
            Err(error) => {
                self.error.get_or_insert(error);
                CpuScopedRasterResult::Unavailable
            }
        }
    }
}
/// The DrawElementImage op: 	ransform replaces the playback matrix for
/// this draw (the state's CTM when drawElementImage recorded it).
fn replay_element(
    transform: &gfx::Transform,
    global_alpha: f32,
    draw: &ElementImageDraw<CanvasRecord>,
    target: &mut RasterTarget<'_>,
    font_render_settings: FontRenderSettings,
) -> io::Result<()> {
    let resolved = draw
        .record
        .BackendRecord()
        .downcast_ref::<CanvasRecordWithSnapshots>()
        .ok_or_else(|| {
            io::Error::other("Canvas2D child record lacks call-time snapshot resolution")
        })?;
    let source = resolved
        .source
        .BackendRecord()
        .downcast_ref::<CanvasChildRecordReplay>()
        .ok_or_else(|| {
            io::Error::other("Canvas2D child record uses an unsupported backend lease")
        })?;
    let count = target.save_count();
    target.save();
    let values = std::array::from_fn(|i| transform.rc(i % 4, i / 4) as f32);
    target.set_matrix44(&SkM44::ColMajor(&values));
    // DrawElementInternal isolates image content for global alpha. The only
    // admitted composite/filter states are the original src-over/none defaults.
    let result = (|| {
        if global_alpha < 1. {
            let mut paint = SkPaint::default();
            paint.setAlphaf(global_alpha);
            let ctm = target.local_to_device();
            let mut inverse = SkM44::default();
            if !ctm.invert(&mut inverse) {
                return Ok(());
            }
            let dst = draw.destination;
            let bounds = ctm
                .asM33()
                .mapRect_value(&SkRect::MakeXYWH(dst.x, dst.y, dst.width, dst.height));
            if !bounds.isFinite() {
                return Ok(());
            }
            target.save();
            target.concat44(&inverse);
            target
                .save_layer(Some(&bounds), Some(&paint))
                .map_err(|e| raster_error("Canvas2D alpha layer failed", e))?;
            target.concat44(&ctm);
        }
        match draw.filter {
            canvas::draw_element_image::ResolvedElementImageFilter::None => {}
        }
        let src = draw.source;
        let dst = draw.destination;
        target.translate(dst.x, dst.y);
        target.scale(dst.width / src.width, dst.height / src.height);
        target.translate(-src.x, -src.y);
        target.clip_rect(
            &SkRect::MakeXYWH(src.x, src.y, src.width, src.height),
            SkClipOp::kIntersect,
            false,
        );
        // The prefix belongs to ContentLayerClientImpl's record, after the
        // source crop clip and before its original operations.
        target.translate(source.offset.x(), source.offset.y());
        // DrawElementImage plays a record with call-time snapshots and no
        // raster-inducing scroll offsets. It has no child list receiver.
        let mut replay = TranslatedCanvas::new(target, false, 1., None)
            .with_font_render_settings(font_render_settings);
        replay.canvas_snapshots = Some(&resolved.replacements);
        let mut provider = CanvasImageProvider {
            frames: draw.animated_image_frame_index_map.as_deref(),
            error: None,
            values: source.list.paint_op_buffer().values().clone(),
        };
        replay.Playback(
            source.list.paint_op_buffer(),
            &mut RasterPlaybackParams {
                raster_inducing_scroll_offsets: None,
                image_provider: Some(&mut provider),
                save_layer_alpha_should_preserve_lcd_text: None,
            },
            true,
            None,
        );
        replay.unwind_to_depth(0);
        replay.finish_replay()?;
        if let Some(error) = provider.error {
            return Err(error);
        }
        Ok(())
    })();
    let restore = target
        .restore_to_count(count)
        .map_err(|e| raster_error("Canvas2D image restore failed", e));
    result.and(restore)
}

impl TranslatedCanvas<'_, '_> {
    pub(super) fn replay_canvas_custom_data(&mut self, id: u32) -> io::Result<()> {
        let Some(snapshots) = self.canvas_snapshots else {
            // CustomData is metadata in ordinary compositor layer replay.
            return Ok(());
        };
        match snapshots
            .get(&id)
            .ok_or_else(|| io::Error::other("unresolved Canvas2D CustomData placeholder"))?
        {
            CanvasSnapshotReplacement::NotCanvas | CanvasSnapshotReplacement::EmptyCanvas => Ok(()),
            CanvasSnapshotReplacement::Bitmap(bitmap) => {
                let info = SkImageInfo::Make(
                    bitmap.width as i32,
                    bitmap.height as i32,
                    SkColorType::kRGBA_8888_SkColorType,
                    SkAlphaType::kPremul_SkAlphaType,
                );
                let pixmap =
                    SkPixmap::new(&info, bitmap.pixels.as_ptr(), bitmap.width as usize * 4);
                let image = unsafe {
                    skia::src::image::SkImage_RasterFactories::RasterFromPixmap(
                        &pixmap,
                        None,
                        std::ptr::null_mut(),
                    )
                }
                .ok_or_else(|| io::Error::other("nested canvas snapshot image failed"))?;
                let bounds = SkRect::MakeWH(bitmap.width as f32, bitmap.height as f32);
                // Source GetCanvasSnapshot draws src==dst, src-over, default
                // image sampling, with ImageAutoDarkMode explicitly disabled.
                unsafe {
                    self.target.draw_image_rect(
                        &image,
                        Some(&bounds),
                        &bounds,
                        &SkSamplingOptions::with_filter(SkFilterMode::kLinear),
                        None,
                        SrcRectConstraint::kStrict_SrcRectConstraint,
                    )
                }
                .map_err(|e| raster_error("nested canvas snapshot draw failed", e))
            }
        }
    }
}
