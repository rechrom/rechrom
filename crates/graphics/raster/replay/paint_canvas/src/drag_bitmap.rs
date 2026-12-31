//! Image::ResizeAndOrientImage, image.cc:125-186, used by DragImage::Create
//! (core/page/drag_image.cc:110-142), fixed Chromium revision
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15. Input pixels retain their original
//! resource owner; only the source's actual resize/orientation/alpha operation
//! allocates an output. The native drag packet uses straight RGBA8.
use crate::{
    convert::ToSkia,
    replay::{orientation_transform, raster_error},
};
use skia::{
    include::core::{
        SkAlphaType::SkAlphaType,
        SkColorType::SkColorType,
        SkSamplingOptions::{SkCubicResampler, SkSamplingOptions},
    },
    raster_target::{PixelFormat, RasterTarget},
    src::core::{
        SkCanvas::SrcRectConstraint, SkConvertPixels::SkConvertPixels, SkImageInfo::SkImageInfo,
        SkPaint::SkPaint, SkPixmap::SkPixmap, SkRect::SkRect,
    },
};
use std::{io, sync::Arc};

pub fn ResizeAndOrientDragImage(
    image: &image_resource::PaintImage,
    respect_orientation: bool,
    scale: (f32, f32),
    opacity: f32,
    nearest: bool,
) -> io::Result<Option<image_resource::ImmutableImageBitmap>> {
    let pixels = image.AcquireBitmapPixels()?;
    let orientation = if image.ForceOrientationIfNecessary(respect_orientation) {
        image.orientation
    } else {
        image_resource::ImageOrientation::kDefault
    };
    ResizeAndOrientDragPixels(
        image.width,
        image.height,
        &pixels,
        image.alpha_type,
        orientation,
        scale,
        opacity,
        nearest,
        true,
    )
}

pub fn ResizeDragImageBitmap(
    bitmap: &image_resource::ImmutableImageBitmap,
    scale: (f32, f32),
    opacity: f32,
    nearest: bool,
) -> io::Result<Option<image_resource::ImmutableImageBitmap>> {
    ResizeAndOrientDragPixels(
        bitmap.width,
        bitmap.height,
        &bitmap.rgba8,
        image_resource::PaintImageAlphaType::Unpremultiplied,
        image_resource::ImageOrientation::kDefault,
        scale,
        opacity,
        nearest,
        true,
    )
}

fn ResizeAndOrientDragPixels(
    width: u32,
    height: u32,
    pixels: &Arc<image_resource::PixelBuffer>,
    alpha: image_resource::PaintImageAlphaType,
    orientation: image_resource::ImageOrientation,
    scale: (f32, f32),
    opacity: f32,
    nearest: bool,
    straight: bool,
) -> io::Result<Option<image_resource::ImmutableImageBitmap>> {
    use image_resource::{ImageOrientation as O, PaintImageAlphaType as A};
    if !scale.0.is_finite()
        || !scale.1.is_finite()
        || !opacity.is_finite()
        || !(0.0..=1.0).contains(&opacity)
    {
        return Err(io::Error::other("invalid drag-image transform/opacity"));
    }
    let mut out_width = f64::from((width as f32 * scale.0).floor());
    let mut out_height = f64::from((height as f32 * scale.1).floor());
    if orientation.uses_width_as_height() {
        std::mem::swap(&mut out_width, &mut out_height);
    }
    if out_width <= 0. || out_height <= 0. {
        return Ok(None);
    }
    if out_width > i32::MAX as f64
        || out_height > i32::MAX as f64
        || width > i32::MAX as u32
        || height > i32::MAX as u32
    {
        return Err(io::Error::other("drag-image dimensions exceed Skia limits"));
    }
    if orientation == O::kDefault && scale == (1., 1.) && opacity == 1. {
        return Ok(Some(if !straight || alpha == A::Unpremultiplied {
            image_resource::ImmutableImageBitmap {
                width,
                height,
                rgba8: pixels.clone(),
            }
        } else {
            StraightDragBitmap(width, height, pixels)?
        }));
    }
    let (w, h) = (out_width as u32, out_height as u32);
    let row_bytes = (w as usize)
        .checked_mul(4)
        .ok_or_else(|| io::Error::other("drag-image row overflow"))?;
    let len = row_bytes
        .checked_mul(h as usize)
        .ok_or_else(|| io::Error::other("drag-image allocation overflow"))?;
    let mut output = Vec::new();
    output.try_reserve_exact(len).map_err(io::Error::other)?;
    output.resize(len, 0);
    let source_info = SkImageInfo::Make(
        width as i32,
        height as i32,
        SkColorType::kRGBA_8888_SkColorType,
        match alpha {
            A::Premultiplied => SkAlphaType::kPremul_SkAlphaType,
            A::Unpremultiplied => SkAlphaType::kUnpremul_SkAlphaType,
        },
    );
    let source_row = (width as usize)
        .checked_mul(4)
        .ok_or_else(|| io::Error::other("drag-image source row overflow"))?;
    if source_row
        .checked_mul(height as usize)
        .is_none_or(|len| len > pixels.len())
    {
        return Err(io::Error::other("drag-image source pixels are incomplete"));
    }
    let pixmap = SkPixmap::new(&source_info, pixels.as_ptr(), source_row);
    let image = unsafe {
        skia::src::image::SkImage_RasterFactories::RasterFromPixmap(
            &pixmap,
            None,
            std::ptr::null_mut(),
        )
    }
    .ok_or_else(|| io::Error::other("drag-image source image allocation failed"))?;
    {
        let mut target = RasterTarget::new(
            &mut output,
            w as i32,
            h as i32,
            row_bytes,
            PixelFormat::Rgba8888,
            None,
        )
        .map_err(|e| raster_error("drag-image target failed", e))?;
        target.concat44(&orientation_transform(
            orientation.to_skia(),
            w as f32,
            h as f32,
        ));
        target.scale(scale.0, scale.1);
        let mut paint = SkPaint::default();
        paint.setAlpha((opacity * 255.) as u32);
        let sampling = if nearest {
            SkSamplingOptions::default()
        } else {
            SkSamplingOptions::with_cubic(SkCubicResampler::CatmullRom())
        };
        let rect = SkRect::MakeWH(width as f32, height as f32);
        unsafe {
            target.draw_image_rect(
                &image,
                Some(&rect),
                &rect,
                &sampling,
                Some(&paint),
                SrcRectConstraint::kStrict_SrcRectConstraint,
            )
        }
        .map_err(|e| raster_error("drag-image draw failed", e))?;
        target
            .finish()
            .map_err(|e| raster_error("drag-image finish failed", e))?;
    }
    Ok(Some(if straight {
        StraightDragBitmap(w, h, &output)?
    } else {
        image_resource::ImmutableImageBitmap {
            width: w,
            height: h,
            rgba8: Arc::new(output.into()),
        }
    }))
}

// Only the native packet boundary normalizes SkBitmap alpha representation.
fn StraightDragBitmap(
    w: u32,
    h: u32,
    output: &[u8],
) -> io::Result<image_resource::ImmutableImageBitmap> {
    let row_bytes = (w as usize)
        .checked_mul(4)
        .ok_or_else(|| io::Error::other("drag packet row overflow"))?;
    let len = row_bytes
        .checked_mul(h as usize)
        .ok_or_else(|| io::Error::other("drag packet size overflow"))?;
    if len > output.len() {
        return Err(io::Error::other("drag packet pixels are incomplete"));
    }
    let premul = SkImageInfo::Make(
        w as i32,
        h as i32,
        SkColorType::kRGBA_8888_SkColorType,
        SkAlphaType::kPremul_SkAlphaType,
    );
    let straight = SkImageInfo::Make(
        w as i32,
        h as i32,
        SkColorType::kRGBA_8888_SkColorType,
        SkAlphaType::kUnpremul_SkAlphaType,
    );
    let mut converted = Vec::new();
    converted.try_reserve_exact(len).map_err(io::Error::other)?;
    converted.resize(len, 0);
    if !unsafe {
        SkConvertPixels(
            &straight,
            converted.as_mut_ptr(),
            row_bytes,
            &premul,
            output.as_ptr(),
            row_bytes,
        )
    }
    .map_err(|e| raster_error("drag-image alpha normalization failed", e))?
    {
        return Err(io::Error::other(
            "drag-image alpha conversion rejected layout",
        ));
    }
    Ok(image_resource::ImmutableImageBitmap {
        width: w,
        height: h,
        rgba8: Arc::new(converted.into()),
    })
}

/// Finish a successful offscreen draw. Both drag paths produce premultiplied
/// pixels. Keep them premultiplied until the last opacity operation.
pub fn finish_drag(
    size: gfx::Size,
    pixels: Vec<u8>,
    opacity: f32,
) -> io::Result<Option<image_resource::ImmutableImageBitmap>> {
    let width = size.width() as u32;
    let height = size.height() as u32;
    if opacity == 1. {
        return StraightDragBitmap(width, height, &pixels).map(Some);
    }
    ResizeAndOrientDragPixels(
        width,
        height,
        &Arc::new(pixels.into()),
        image_resource::PaintImageAlphaType::Premultiplied,
        image_resource::ImageOrientation::kDefault,
        (1., 1.),
        opacity,
        false,
        true,
    )
}

/// DataTransfer::CreateDragImage -> DragImage::Create -> DragImage::Scale,
/// data_transfer.cc:500-515, drag_image.cc:301-312. Do not normalize to the
/// native packet's straight alpha before the source CPU convolution.
pub fn ScaleCachedDragImage(
    image: &image_resource::PaintImage,
    scale: f32,
    nearest: bool,
) -> io::Result<Option<image_resource::ImmutableImageBitmap>> {
    let pixels = image.AcquireBitmapPixels()?;
    let orientation = image.orientation; // Create uses kRespectImageOrientation.
    let Some(bitmap) = ResizeAndOrientDragPixels(
        image.width,
        image.height,
        &pixels,
        image.alpha_type,
        orientation,
        (1., 1.),
        1.,
        false,
        false,
    )?
    else {
        return Ok(None);
    };
    let alpha = if orientation == image_resource::ImageOrientation::kDefault {
        image.alpha_type
    } else {
        image_resource::PaintImageAlphaType::Premultiplied
    };
    ScaleDragPixels(&bitmap, alpha, scale, nearest)
}
pub(super) fn ScaleDragPixels(
    bitmap: &image_resource::ImmutableImageBitmap,
    alpha: image_resource::PaintImageAlphaType,
    scale: f32,
    nearest: bool,
) -> io::Result<Option<image_resource::ImmutableImageBitmap>> {
    if !scale.is_finite() {
        return Err(io::Error::other("invalid DragImage::Scale"));
    }
    let width = (bitmap.width as f32 * scale) as i32;
    let height = (bitmap.height as f32 * scale) as i32;
    if width <= 0 || height <= 0 {
        return Ok(None);
    }
    let stride = (bitmap.width as usize)
        .checked_mul(4)
        .ok_or_else(|| io::Error::other("cached drag stride overflow"))?;
    let Some(pixels) = crate::resize::Resize(
        &bitmap.rgba8,
        (bitmap.width, bitmap.height),
        stride,
        true,
        (width as u32, height as u32),
        if nearest {
            crate::resize::ResizeMethod::Box
        } else {
            crate::resize::ResizeMethod::Lanczos3
        },
    )?
    else {
        return Ok(None);
    };
    Ok(Some(
        if alpha == image_resource::PaintImageAlphaType::Premultiplied {
            StraightDragBitmap(width as u32, height as u32, &pixels)?
        } else {
            image_resource::ImmutableImageBitmap {
                width: width as u32,
                height: height as u32,
                rgba8: Arc::new(pixels.into()),
            }
        },
    ))
}
