//! Native N32 pixels shared by software draws and pass filters.
use gfx::geometry::{Rect, Size};
use skia::{
    include::core::{SkAlphaType::SkAlphaType, SkColorType::SkColorType},
    raster_target::PixelFormat as TranslatedPixelFormat,
    src::{
        core::{SkData::SkData, SkImageInfo::SkImageInfo, SkRect::SkRect},
        image::{SkImage::SkImage, SkImage_RasterFactories::RasterFromData},
    },
};
use std::{io, sync::Arc};
use viz_common::shared_image_format::{SharedImageFormat, SinglePlaneFormat};

pub struct PassBacking {
    rect: Rect,
    pixels: Arc<Vec<u32>>,
    pub drawn_rect: Rect,
}

impl PassBacking {
    // SoftwareRenderer allocates native 32-bit SkBitmap pass backings.
    // Keep the SkImage metadata in sync with the canvas that populated them.
    pub const FORMAT: SharedImageFormat = match TranslatedPixelFormat::N32 {
        TranslatedPixelFormat::Rgba8888 => SinglePlaneFormat::RGBA_8888,
        TranslatedPixelFormat::Bgra8888 => SinglePlaneFormat::BGRA_8888,
        TranslatedPixelFormat::Bgrx8888 => unreachable!(),
    };

    pub fn new(rect: Rect) -> io::Result<Self> {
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

    /// Allocation dimensions determine the immutable row stride.
    pub fn rect(&self) -> Rect {
        self.rect
    }

    pub fn set_origin(&mut self, x: i32, y: i32) {
        self.rect.set_x(x);
        self.rect.set_y(y);
    }

    pub fn pixels(&self) -> &[u32] {
        self.pixels.as_slice()
    }

    pub fn pixels_mut(&mut self) -> &mut [u32] {
        Arc::make_mut(&mut self.pixels).as_mut_slice()
    }

    pub fn image(&self) -> io::Result<Arc<dyn SkImage>> {
        self.image_for_size(self.rect.size())
    }

    // Source: components/viz/service/display/skia_renderer.cc:326-362.
    // Clamp the shader to valid texels even when the pass allocation is
    // rounded up or reused. The pixels still use the allocation's stride.
    pub fn image_for_size(&self, size: Size) -> io::Result<Arc<dyn SkImage>> {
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

pub fn raster_error(context: &'static str, error: impl core::fmt::Debug) -> io::Error {
    io::Error::other(format!("{context}: {error:?}"))
}

pub fn rect(value: Rect) -> SkRect {
    SkRect::MakeLTRB(
        value.x() as f32,
        value.y() as f32,
        value.right() as f32,
        value.bottom() as f32,
    )
}

pub fn image_info(width: i32, height: i32, format: SharedImageFormat) -> io::Result<SkImageInfo> {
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
