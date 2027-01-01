//! Embedding boundary for the translated CPU Canvas.
//!
//! This module contains no replacement raster algorithms and receives no native
//! source-line credit. Pixels remain exclusively borrowed until Canvas teardown.
//! Browser replay migration can use this boundary without importing the legacy
//! skia crate's Canvas, Pixmap, PixelStorage or compatibility algorithms.

use core::{marker::PhantomData, pin::Pin, ptr::NonNull};

use crate::include::core::{
    SkAlphaType::SkAlphaType, SkClipOp::SkClipOp, SkColorType::SkColorType,
    SkSamplingOptions::SkSamplingOptions, SkSurfaceProps::SkSurfaceProps,
};
use crate::src::core::{
    SkBlendMode::SkBlendMode,
    SkCanvas::{SaveLayerRec, SkCanvas, SrcRectConstraint},
    SkColor::{SkColor, SkColor4f},
    SkColorSpace::SkColorSpace,
    SkFont::SkFont,
    SkImageInfo::SkImageInfo,
    SkM44::SkM44,
    SkMatrix::SkMatrix,
    SkPaint::SkPaint,
    SkPath::SkPath,
    SkPoint::SkPoint,
    SkRRect::SkRRect,
    SkRect::SkRect,
    SkTextBlob::SkTextBlob,
};
use crate::src::image::SkImage::SkImage;
use crate::RasterError;
use std::sync::Arc;

/// Byte order in the host mapping, independent of the native N32 configuration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PixelFormat {
    Rgba8888,
    Bgra8888,
    Bgrx8888,
}

impl PixelFormat {
    /// Native premultiplied render-pass storage (SkColorType.h:147-155).
    pub const N32: Self = if crate::src::core::SkColorPriv::SK_PMCOLOR_IS_BGRA {
        Self::Bgra8888
    } else {
        Self::Rgba8888
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TargetError {
    InvalidLayout,
    BufferTooSmall,
    CanvasCreationFailed,
}

/// Row operations for direct compositing of an N32 render-pass backing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum N32BlitMode {
    Src,
    SrcOver,
}

fn rgba8888_row_bytes(width: u32, height: u32, len: usize) -> Option<usize> {
    if width == 0 || height == 0 || width > (i32::MAX as u32) / 4 {
        return None;
    }
    let row_bytes = (width as usize).checked_mul(4)?;
    let length = row_bytes.checked_mul(height as usize)?;
    (length <= isize::MAX as usize && length == len).then_some(row_bytes)
}

/// Skia src/codec/SkSwizzler.cpp:488-506 and src/opts/SkSwizzler_opts.inc:
/// 98-112, 208-235, 330-368. The same selected SkOpts kernels handle a
/// borrowed source and a decoder's exclusive destination.
fn convert_n32_rows(
    row_bytes: usize,
    output: &mut [u8],
    source: Option<&[u8]>,
    premultiplied: bool,
) {
    use crate::src::core::SkColorPriv::SK_PMCOLOR_IS_BGRA;
    use crate::src::opts::SkSwizzler_opts::{RGBA_to_BGRA, RGBA_to_bgrA, RGBA_to_rgbA};

    if premultiplied && !SK_PMCOLOR_IS_BGRA {
        if let Some(src) = source {
            output.copy_from_slice(src);
        }
        return;
    }
    let width = (row_bytes / 4) as i32;
    for (y, row) in output.chunks_exact_mut(row_bytes).enumerate() {
        let dst = row.as_mut_ptr().cast::<u32>();
        let src = source.map_or(dst.cast_const(), |bytes| bytes[y * row_bytes..].as_ptr().cast());
        // SAFETY: validated tight RGBA rows. The buffers are disjoint or
        // identical. Each kernel loads its pixel/block before storing it.
        unsafe {
            if premultiplied {
                RGBA_to_BGRA(dst, src, width);
            } else if SK_PMCOLOR_IS_BGRA {
                RGBA_to_bgrA(dst, src, width);
            } else {
                RGBA_to_rgbA(dst, src, width);
            }
        }
    }
}

/// Convert the decoder's exclusively owned RGBA pixels to native N32.
/// No other observer may retain a view of the unconverted frame.
pub fn convert_rgba8888_to_n32_in_place(
    width: u32,
    height: u32,
    pixels: &mut [u8],
    premultiplied: bool,
) -> Option<()> {
    let row_bytes = rgba8888_row_bytes(width, height, pixels.len())?;
    convert_n32_rows(row_bytes, pixels, None, premultiplied);
    Some(())
}

fn copy_n32_rgba8888(
    width: u32,
    height: u32,
    pixels: &[u8],
    premultiplied: bool,
) -> Option<Vec<u8>> {
    let row_bytes = rgba8888_row_bytes(width, height, pixels.len())?;
    let mut output = Vec::new();
    output.try_reserve_exact(pixels.len()).ok()?;
    output.resize(pixels.len(), 0);
    convert_n32_rows(row_bytes, &mut output, Some(pixels), premultiplied);
    Some(output)
}

/// Copy a shared straight-alpha RGBA8888 image into premultiplied native N32.
pub fn premultiply_n32_rgba8888(width: u32, height: u32, pixels: &[u8]) -> Option<Vec<u8>> {
    copy_n32_rgba8888(width, height, pixels, false)
}

/// Copy shared premultiplied RGBA8888 pixels in native N32 byte order
/// without applying alpha a second time.
pub fn native_n32_from_premultiplied_rgba8888(
    width: u32,
    height: u32,
    pixels: &[u8],
) -> Option<Vec<u8>> {
    copy_n32_rgba8888(width, height, pixels, true)
}

#[cfg(test)]
mod image_upload_tests {
    #[test]
    fn exclusive_decode_matches_shared_upload_across_rows_and_tails() {
        for width in [1u32, 7, 8, 17, 33] {
            let src: Vec<u8> = (0..width * 4 * 3).map(|i| (i * 57) as u8).collect();
            for premultiplied in [false, true] {
                let expected = super::copy_n32_rgba8888(width, 3, &src, premultiplied).unwrap();
                let mut pixels = src.clone();
                super::convert_rgba8888_to_n32_in_place(width, 3, &mut pixels, premultiplied)
                    .unwrap();
                assert_eq!(pixels, expected);
            }
        }
        let mut short = [1, 2, 3];
        assert!(super::convert_rgba8888_to_n32_in_place(1, 1, &mut short, false).is_none());
        assert_eq!(short, [1, 2, 3]);
    }

    #[test]
    fn premultiplied_upload_only_changes_native_channel_order() {
        let input = [10, 20, 30, 40, 50, 60, 70, 80];
        let actual = super::native_n32_from_premultiplied_rgba8888(2, 1, &input)
            .expect("valid premultiplied bitmap");
        let expected = if crate::src::core::SkColorPriv::SK_PMCOLOR_IS_BGRA {
            vec![30, 20, 10, 40, 70, 60, 50, 80]
        } else {
            input.to_vec()
        };
        assert_eq!(actual, expected);
    }

    #[test]
    fn premultiplied_upload_rejects_invalid_storage() {
        assert!(super::native_n32_from_premultiplied_rgba8888(0, 1, &[]).is_none());
        assert!(super::native_n32_from_premultiplied_rgba8888(1, 1, &[0; 3]).is_none());
    }
}

/// A pinned, concrete CPU Canvas over initialized, host-owned 32-bit pixels.
///
/// The Canvas/device may retain the raw address but never owns the host buffer.
/// No pixels, Canvas pointer, snapshot or device reference escapes this owner.
/// Dropping an unfinished target cancels layers; call `finish` and propagate its
/// result before publishing a rendered frame.
pub struct RasterTarget<'pixels> {
    canvas: Pin<Box<SkCanvas<'pixels>>>,
    pixels: NonNull<u8>,
    pixel_len: usize,
    width: i32,
    height: i32,
    row_bytes: usize,
    format: PixelFormat,
    _pixels: PhantomData<&'pixels mut [u8]>,
}

impl<'pixels> RasterTarget<'pixels> {
    /// Preserve the tile's position in picture device space for analytic AA.
    pub fn set_raster_phase_origin(&mut self, x: i32, y: i32) {
        self.canvas.as_mut().setRasterPhaseOrigin(x, y);
    }

    /// Source: SkCanvas::imageInfo / SkCanvas::getBaseProps. Picture shaders
    /// choose their cached raster tile from the actual destination color and
    /// surface identities, not from an embedding-wide default.
    pub fn image_info(&self) -> SkImageInfo {
        self.canvas.as_ref().get_ref().imageInfo()
    }

    pub fn surface_props(&self) -> SkSurfaceProps {
        self.canvas.as_ref().get_ref().getBaseProps()
    }

    /// Borrow the entire visible target, including any padding between rows.
    /// `row_bytes` is the physical stride; `width` remains the visible width.
    pub fn new(
        pixels: &'pixels mut [u8],
        width: i32,
        height: i32,
        row_bytes: usize,
        format: PixelFormat,
        props: Option<&SkSurfaceProps>,
    ) -> Result<Self, TargetError> {
        Self::new_with_color_space(pixels, width, height, row_bytes, format, None, props)
    }

    /// Wraps pixels with the exact color identity selected by the embedding.
    /// This is the Rust form of `SkSurfaces::WrapPixels(SkImageInfo, ...)` used
    /// by Chromium's `RasterBufferProvider::PlaybackToMemory`.
    pub fn new_with_color_space(
        pixels: &'pixels mut [u8],
        width: i32,
        height: i32,
        row_bytes: usize,
        format: PixelFormat,
        color_space: Option<Arc<SkColorSpace>>,
        props: Option<&SkSurfaceProps>,
    ) -> Result<Self, TargetError> {
        let (color_type, alpha_type) = match format {
            PixelFormat::Rgba8888 => (
                SkColorType::kRGBA_8888_SkColorType,
                SkAlphaType::kPremul_SkAlphaType,
            ),
            PixelFormat::Bgra8888 => (
                SkColorType::kBGRA_8888_SkColorType,
                SkAlphaType::kPremul_SkAlphaType,
            ),
            PixelFormat::Bgrx8888 => (
                SkColorType::kBGRA_8888_SkColorType,
                SkAlphaType::kOpaque_SkAlphaType,
            ),
        };
        let info =
            SkImageInfo::MakeWithColorSpace(width, height, color_type, alpha_type, color_space);
        if !crate::src::image::SkSurface_Raster::SkSurfaceValidateRasterInfo(&info, row_bytes) {
            return Err(TargetError::InvalidLayout);
        }
        let required = info.computeByteSize(row_bytes);
        let available = pixels.len();
        if required == usize::MAX || required > available {
            return Err(TargetError::BufferTooSmall);
        }
        // The u32 slice establishes initialization, alignment, allocation length
        // and exclusivity. Its borrow is retained by the returned target. The
        // original MakeRasterDirect installs nonowning pixels; no release
        // callback or replacement pixel owner is introduced here.
        let pixel_address = NonNull::new(pixels.as_mut_ptr()).ok_or(TargetError::BufferTooSmall)?;
        let canvas = unsafe {
            SkCanvas::MakeRasterDirect(&info, pixels.as_mut_ptr().cast(), row_bytes, props)
        }
        .ok_or(TargetError::CanvasCreationFailed)?;
        Ok(Self {
            canvas,
            pixels: pixel_address,
            pixel_len: available,
            width,
            height,
            row_bytes,
            format,
            _pixels: PhantomData,
        })
    }

    /// Composite a clipped, pixel-aligned N32 sprite using Skia's original
    /// `SkBlitRow` implementation.
    ///
    /// This is the same terminal row operation used by Skia's sprite blitter;
    /// it avoids rebuilding an image shader for a 1:1 render-pass draw. The
    /// caller supplies device-space coordinates after applying Canvas' matrix
    /// and clip. Returning `false` means the validated N32 fast path does not
    /// apply and Canvas must perform the draw.
    pub fn blit_n32(
        &mut self,
        source: &[u8],
        source_width: i32,
        source_height: i32,
        source_row_bytes: usize,
        source_x: i32,
        source_y: i32,
        destination_x: i32,
        destination_y: i32,
        width: i32,
        height: i32,
        mode: N32BlitMode,
        alpha: u8,
        source_opaque: bool,
    ) -> bool {
        let mut trace = browser_tracing::span("renderer", "Renderer.Skia.N32Blit");
        trace.set("mode", mode as u8 as f64);
        trace.set("pixels", width.max(0) as f64 * height.max(0) as f64);
        let matches_n32 = self.format == PixelFormat::N32
            || (self.format == PixelFormat::Bgrx8888 && PixelFormat::N32 == PixelFormat::Bgra8888);
        if !matches_n32
            || source_width <= 0
            || source_height <= 0
            || width <= 0
            || height <= 0
            || source_x < 0
            || source_y < 0
            || destination_x < 0
            || destination_y < 0
            || source_x.saturating_add(width) > source_width
            || source_y.saturating_add(height) > source_height
            || destination_x.saturating_add(width) > self.width
            || destination_y.saturating_add(height) > self.height
            || source_row_bytes < source_width as usize * 4
            || self.row_bytes < self.width as usize * 4
            || source_row_bytes % 4 != 0
            || self.row_bytes % 4 != 0
            || source_row_bytes
                .checked_mul(source_height as usize)
                .is_none_or(|required| required > source.len())
            || self
                .row_bytes
                .checked_mul(self.height as usize)
                .is_none_or(|required| required > self.pixel_len)
            || (mode == N32BlitMode::Src && alpha != 255)
        {
            return false;
        }

        let source_stride = source_row_bytes / 4;
        let destination_stride = self.row_bytes / 4;
        let source_start = source_y as usize * source_stride + source_x as usize;
        let destination_start =
            destination_y as usize * destination_stride + destination_x as usize;

        let mut flags = 0;
        if mode == N32BlitMode::SrcOver && !source_opaque {
            flags |= crate::src::core::SkBlitRow::SkBlitRow::kSrcPixelAlpha_Flag32;
        }
        if alpha != 255 {
            flags |= crate::src::core::SkBlitRow::SkBlitRow::kGlobalAlpha_Flag32;
        }
        let procedure = crate::src::core::SkBlitRow::SkBlitRow::Factory32_raw(flags);
        // Validation above proves every addressed row lies inside its live
        // allocation. Raster resources and render-pass targets are disjoint
        // owners, satisfying SkBlitRow's source/destination alias contract.
        unsafe {
            let mut src = source.as_ptr().cast::<u32>().add(source_start);
            let mut dst = self.pixels.as_ptr().cast::<u32>().add(destination_start);
            for _ in 0..height {
                procedure(dst, src, width, alpha as u32);
                src = src.add(source_stride);
                dst = dst.add(destination_stride);
            }
        }
        true
    }

    // End the temporary Pin borrow before calling any operation that can restore
    // a layer or invoke a device callback. The Box continues to pin the same
    // complete Canvas; no whole-Canvas reference crosses the raw call.
    fn canvas_address(&mut self) -> NonNull<SkCanvas<'pixels>> {
        unsafe { NonNull::from(self.canvas.as_mut().get_unchecked_mut()) }
    }

    pub fn clear(&mut self, color: SkColor) -> Result<(), RasterError> {
        unsafe { SkCanvas::clear_raw(self.canvas_address(), color) }
    }

    pub fn save(&mut self) -> i32 {
        unsafe { self.canvas.as_mut().save() }
    }

    pub fn save_count(&self) -> i32 {
        self.canvas.as_ref().get_ref().getSaveCount()
    }

    pub fn restore(&mut self) -> Result<(), RasterError> {
        unsafe { SkCanvas::restore_raw(self.canvas_address()) }
    }

    pub fn restore_to_count(&mut self, count: i32) -> Result<(), RasterError> {
        unsafe { SkCanvas::restoreToCount_raw(self.canvas_address(), count) }
    }

    pub fn set_matrix(&mut self, matrix: &SkMatrix) {
        unsafe { self.canvas.as_mut().setMatrix(matrix) }
    }

    pub fn set_matrix44(&mut self, matrix: &SkM44) {
        unsafe { self.canvas.as_mut().setMatrix44(matrix) }
    }

    pub fn translate(&mut self, x: f32, y: f32) {
        unsafe { self.canvas.as_mut().translate(x, y) }
    }

    pub fn scale(&mut self, x: f32, y: f32) {
        unsafe { self.canvas.as_mut().scale(x, y) }
    }

    pub fn concat(&mut self, matrix: &SkMatrix) {
        unsafe { self.canvas.as_mut().concat(matrix) }
    }

    pub fn concat44(&mut self, matrix: &SkM44) {
        unsafe { self.canvas.as_mut().concat44(matrix) }
    }

    pub fn local_to_device(&self) -> SkM44 {
        self.canvas.as_ref().get_ref().getLocalToDevice()
    }

    pub fn local_clip_bounds(&self) -> SkRect {
        self.canvas.as_ref().get_ref().getLocalClipBounds()
    }

    /// Copy a device-space rectangle into caller-owned storage while preserving
    /// the target's exclusive Canvas/device lease. The destination layout is
    /// validated here so the embedding never needs the raw Canvas pointer.
    pub fn read_pixels(
        &mut self,
        dst_info: &SkImageInfo,
        pixels: &mut [u8],
        row_bytes: usize,
        x: i32,
        y: i32,
    ) -> Result<bool, RasterError> {
        if !dst_info.validRowBytes(row_bytes) {
            return Ok(false);
        }
        let required = dst_info.computeByteSize(row_bytes);
        if required == usize::MAX || required > pixels.len() {
            return Ok(false);
        }
        unsafe {
            self.canvas
                .as_mut()
                .readPixels_raw(dst_info, pixels.as_mut_ptr(), row_bytes, x, y)
        }
    }

    /// Copy initialized source pixels through SkCanvas::writePixels. Canvas
    /// intentionally ignores its matrix for this device-space operation.
    ///
    /// # Safety
    /// The source slice must not overlap the exclusively borrowed destination.
    pub unsafe fn write_pixels(
        &mut self,
        src_info: &SkImageInfo,
        pixels: &[u8],
        row_bytes: usize,
        x: i32,
        y: i32,
    ) -> Result<bool, RasterError> {
        if !src_info.validRowBytes(row_bytes) {
            return Ok(false);
        }
        let required = src_info.computeByteSize(row_bytes);
        if required == usize::MAX || required > pixels.len() {
            return Ok(false);
        }
        unsafe {
            SkCanvas::writePixels_raw(
                self.canvas_address(),
                src_info,
                pixels.as_ptr(),
                row_bytes,
                x,
                y,
            )
        }
    }

    pub fn clip_rect(&mut self, rect: &SkRect, op: SkClipOp, antialias: bool) {
        unsafe { self.canvas.as_mut().clipRect(rect, op, antialias) }
    }

    pub fn clip_rrect(&mut self, rect: &SkRRect, op: SkClipOp, antialias: bool) {
        unsafe { self.canvas.as_mut().clipRRect(rect, op, antialias) }
    }

    pub fn clip_path(&mut self, path: &SkPath, op: SkClipOp, antialias: bool) {
        unsafe { self.canvas.as_mut().clipPath(path, op, antialias) }
    }

    pub fn save_layer(
        &mut self,
        bounds: Option<&SkRect>,
        paint: Option<&SkPaint>,
    ) -> Result<i32, RasterError> {
        unsafe {
            self.canvas
                .as_mut()
                .saveLayer(&SaveLayerRec::new(bounds, paint, 0))
        }
    }

    pub fn save_layer_rec(&mut self, record: &SaveLayerRec<'_>) -> Result<i32, RasterError> {
        unsafe { self.canvas.as_mut().saveLayer(record) }
    }

    pub fn draw_color(&mut self, color: &SkColor4f, mode: SkBlendMode) -> Result<(), RasterError> {
        unsafe { SkCanvas::drawColor_raw(self.canvas_address(), color, mode) }
    }

    /// # Safety
    /// Paint resources obey the same synchronous lifetime and alias contract as
    /// the other draw methods on this target.
    pub unsafe fn draw_paint(&mut self, paint: &SkPaint) -> Result<(), RasterError> {
        unsafe { SkCanvas::drawPaint_raw(self.canvas_address(), paint) }
    }

    /// Draw through the original Canvas -> Device -> Draw -> Blitter chain.
    ///
    /// # Safety
    /// Paint's shader, filter and image resources must meet the translated
    /// Canvas draw contract, including their backing lifetimes and alias rules.
    /// The exclusive destination pixel lease is supplied by this target.
    pub unsafe fn draw_rect(&mut self, rect: &SkRect, paint: &SkPaint) -> Result<(), RasterError> {
        unsafe { SkCanvas::drawRect_raw(self.canvas_address(), rect, paint) }
    }

    /// # Safety
    /// Same resource and alias requirements as `draw_rect`; path and paint must
    /// remain valid throughout the synchronous draw and its callbacks.
    pub unsafe fn draw_path(&mut self, path: &SkPath, paint: &SkPaint) -> Result<(), RasterError> {
        unsafe { SkCanvas::drawPath_raw(self.canvas_address(), path, paint) }
    }

    /// # Safety
    /// Same resource and alias requirements as `draw_rect`.
    pub unsafe fn draw_rrect(
        &mut self,
        rect: &SkRRect,
        paint: &SkPaint,
    ) -> Result<(), RasterError> {
        unsafe { SkCanvas::drawRRect_raw(self.canvas_address(), rect, paint) }
    }

    /// # Safety
    /// Same resource and alias requirements as `draw_rect`.
    pub unsafe fn draw_drrect(
        &mut self,
        outer: &SkRRect,
        inner: &SkRRect,
        paint: &SkPaint,
    ) -> Result<(), RasterError> {
        unsafe { SkCanvas::drawDRRect_raw(self.canvas_address(), outer, inner, paint) }
    }

    /// # Safety
    /// Same resource and alias requirements as `draw_rect`.
    pub unsafe fn draw_oval(&mut self, oval: &SkRect, paint: &SkPaint) -> Result<(), RasterError> {
        unsafe { SkCanvas::drawOval_raw(self.canvas_address(), oval, paint) }
    }

    /// # Safety
    /// Same resource and alias requirements as `draw_rect`.
    pub unsafe fn draw_line(
        &mut self,
        start: SkPoint,
        end: SkPoint,
        paint: &SkPaint,
    ) -> Result<(), RasterError> {
        unsafe {
            SkCanvas::drawLine_raw(
                self.canvas_address(),
                start.fX,
                start.fY,
                end.fX,
                end.fY,
                paint,
            )
        }
    }

    /// Draw already decoded image resources through the original image shader
    /// and sampling pipeline; this boundary does not add a decoder or resampler.
    ///
    /// # Safety
    /// Image pixels must remain initialized/readable and disjoint from this
    /// target throughout drawing. Paint resources obey `draw_rect`'s contract.
    pub unsafe fn draw_image_rect(
        &mut self,
        image: &Arc<dyn SkImage>,
        source: Option<&SkRect>,
        destination: &SkRect,
        sampling: &SkSamplingOptions,
        paint: Option<&SkPaint>,
        constraint: SrcRectConstraint,
    ) -> Result<(), RasterError> {
        unsafe {
            SkCanvas::drawImageRect_raw(
                self.canvas_address(),
                image,
                source,
                destination,
                sampling,
                paint,
                constraint,
            )
        }
    }

    /// Replay glyph IDs and positions supplied by the browser's shaping owner.
    /// No text reshaping or alternate glyph rasterizer runs in this boundary.
    ///
    /// # Safety
    /// Positions must contain one entry per glyph. Font/typeface/scaler backing
    /// and paint resources obey the native drawGlyphs resource contract and must
    /// not alias the exclusively borrowed destination pixels.
    pub unsafe fn draw_glyphs(
        &mut self,
        glyphs: &[u16],
        positions: &[SkPoint],
        origin: SkPoint,
        font: &SkFont,
        paint: &SkPaint,
    ) -> Result<(), RasterError> {
        unsafe {
            SkCanvas::drawGlyphs_raw(
                self.canvas_address(),
                glyphs,
                positions,
                origin,
                font,
                paint,
            )
        }
    }

    /// Draw the immutable positioned-glyph representation produced by
    /// ShapeResultBloberizer.  Keeping the blob intact preserves Skia's
    /// horizontal-positioning path instead of expanding every glyph to an
    /// independent two-dimensional position at the embedding boundary.
    ///
    /// # Safety
    /// Blob font/typeface/scaler backing and paint resources must remain alive
    /// for the synchronous draw and must not alias the destination pixels.
    pub unsafe fn draw_text_blob(
        &mut self,
        blob: &crate::include::core::SkRefCnt::sk_sp<SkTextBlob>,
        origin: SkPoint,
        paint: &SkPaint,
    ) -> Result<(), RasterError> {
        unsafe {
            SkCanvas::drawTextBlob_shared_raw(
                self.canvas_address(),
                blob,
                origin.fX,
                origin.fY,
                paint,
            )
        }
    }

    /// Complete deferred restores before releasing the host buffer borrow.
    /// A failure is returned to the embedding; no legacy backend is retried.
    pub fn finish(mut self) -> Result<(), RasterError> {
        unsafe { SkCanvas::try_finish_raw(self.canvas_address()) }
    }
}
