//! ImageBitmap, Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/imagebitmap/image_bitmap.cc (ParseDstSize :64-86, ParseOptions
//! :88-180, DstBufferSizeHasOverflow :200-217, ApplyTransformsFromOptions
//! :223-241, the per-source constructors, Transfer, close, width / height)
//! and the crop-rect normalization of modules/canvas/imagebitmap/
//! image_bitmap_factories.cc (NormalizedCropRect :86-96).
//!
//! An ImageBitmap holds one immutable frame (Blink's StaticBitmapImage, here
//! the [`Canvas2DImage`] drawImage and createPattern already draw), so
//! drawing a bitmap shares its pixels by `Arc`. The pixel half of
//! StaticBitmapImageTransform::Apply (crop, orientation, resize, flipY and
//! the alpha representation) runs on the CPU frame here.
#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use crate::canvas_pattern::{Canvas2DImage, Canvas2DImageAlpha};

/// A crop rectangle in source pixels (gfx::Rect).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageBitmapCropRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// image_bitmap_factories.cc NormalizedCropRect (:86-96): a negative width
/// or height flips the rectangle onto the other side of its origin.
pub fn NormalizedCropRect(x: i32, y: i32, width: i32, height: i32) -> ImageBitmapCropRect {
    let (mut x, mut y, mut width, mut height) = (x, y, width, height);
    if width < 0 {
        x = x.saturating_add(width);
        width = 0i32.saturating_sub(width);
    }
    if height < 0 {
        y = y.saturating_add(height);
        height = 0i32.saturating_sub(height);
    }
    ImageBitmapCropRect {
        x,
        y,
        width,
        height,
    }
}

/// ImageBitmapOptions.imageOrientation (image_bitmap_options.idl).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageOrientationOption {
    #[default]
    FromImage,
    None,
    FlipY,
}

/// ImageBitmapOptions.premultiplyAlpha.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PremultiplyAlphaOption {
    None,
    Premultiply,
    #[default]
    Default,
}

/// ImageBitmapOptions.colorSpaceConversion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorSpaceConversionOption {
    None,
    #[default]
    Default,
}

/// ImageBitmapOptions.resizeQuality.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResizeQualityOption {
    Pixelated,
    #[default]
    Low,
    Medium,
    High,
}

/// The converted ImageBitmapOptions dictionary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImageBitmapOptions {
    pub image_orientation: ImageOrientationOption,
    pub premultiply_alpha: PremultiplyAlphaOption,
    pub color_space_conversion: ColorSpaceConversionOption,
    pub resize_width: Option<u32>,
    pub resize_height: Option<u32>,
    pub resize_quality: ResizeQualityOption,
}

impl ImageBitmapOptions {
    /// Whether the decoder should premultiply (image_bitmap_factories.cc
    /// ScheduleAsyncImageBitmapDecoding's alpha option).
    pub fn PremultiplyAlpha(&self) -> bool {
        self.premultiply_alpha != PremultiplyAlphaOption::None
    }
}

/// An EXIF orientation of a decoded source (ImageOrientationEnum, 1..=8;
/// 1 is the default top-left orientation).
pub type SourceOrientation = u8;

/// ImageBitmap::ParsedOptions (the members ApplyTransformsFromOptions
/// reads).
#[derive(Clone, Copy, Debug)]
struct ParsedOptions {
    flip_y: bool,
    premultiply_alpha: bool,
    orientation_from_image: bool,
    source_orientation: SourceOrientation,
    /// The crop rect (or the oriented source size) in oriented source space.
    source_rect: ImageBitmapCropRect,
    dest_width: u32,
    dest_height: u32,
    pixelated: bool,
}

/// ImageOrientation::UsesWidthAsHeight: the orientations that transpose.
fn UsesWidthAsHeight(orientation: SourceOrientation) -> bool {
    matches!(orientation, 5..=8)
}

/// image_bitmap.cc ParseDstSize (:64-86).
fn ParseDstSize(options: &ImageBitmapOptions, src: &ImageBitmapCropRect) -> (u32, u32) {
    let clamp = |value: f32| -> u32 {
        if value.is_nan() || value <= 0.0 {
            0
        } else if value >= u32::MAX as f32 {
            u32::MAX
        } else {
            value as u32
        }
    };
    match (options.resize_width, options.resize_height) {
        (None, None) => (src.width.max(0) as u32, src.height.max(0) as u32),
        (Some(width), Some(height)) => (width, height),
        (Some(width), None) => (
            width,
            clamp((width as f32 / src.width as f32 * src.height as f32).ceil()),
        ),
        (None, Some(height)) => (
            clamp((height as f32 / src.height as f32 * src.width as f32).ceil()),
            height,
        ),
    }
}

/// image_bitmap.cc ParseOptions (:88-180). `source_size` is the source's
/// stored (pre-orientation) size.
fn ParseOptions(
    options: &ImageBitmapOptions,
    crop_rect: Option<ImageBitmapCropRect>,
    source_size: (u32, u32),
    source_orientation: SourceOrientation,
) -> ParsedOptions {
    // kFlipY flips; kFromImage and kNone both respect the source
    // orientation (kCreateImageBitmapOrientationNone is a disabled-by-default
    // feature, so "none" keeps orientation_from_image).
    let flip_y = options.image_orientation == ImageOrientationOption::FlipY;
    let premultiply_alpha = options.premultiply_alpha != PremultiplyAlphaOption::None;
    let oriented = if UsesWidthAsHeight(source_orientation) {
        (source_size.1, source_size.0)
    } else {
        source_size
    };
    // `source_rect` (the oriented-space crop) is Blink's replacement for the
    // pre-orientation `crop_rect` (crbug.com/40773069); dest_size derives
    // from it.
    let source_rect = crop_rect.unwrap_or(ImageBitmapCropRect {
        x: 0,
        y: 0,
        width: oriented.0.min(i32::MAX as u32) as i32,
        height: oriented.1.min(i32::MAX as u32) as i32,
    });
    let (dest_width, dest_height) = ParseDstSize(options, &source_rect);
    ParsedOptions {
        flip_y,
        premultiply_alpha,
        orientation_from_image: true,
        source_orientation,
        source_rect,
        dest_width,
        dest_height,
        // FilterQuality kNone for "pixelated"; the other qualities sample.
        pixelated: options.resize_quality == ResizeQualityOption::Pixelated,
    }
}

/// image_bitmap.cc DstBufferSizeHasOverflow (:200-217): the N32 buffer of
/// the crop and of the resized frame must fit an unsigned byte count.
fn DstBufferSizeHasOverflow(options: &ParsedOptions) -> bool {
    let bytes = |width: u64, height: u64| width.checked_mul(height).and_then(|n| n.checked_mul(4));
    let fits = |n: Option<u64>| n.is_some_and(|n| n <= u32::MAX as u64);
    !fits(bytes(
        options.source_rect.width.max(0) as u64,
        options.source_rect.height.max(0) as u64,
    )) || !fits(bytes(options.dest_width as u64, options.dest_height as u64))
}

/// One source pixel as premultiplied f32 RGBA.
fn PremultipliedAt(image: &Canvas2DImage, x: i64, y: i64) -> [f32; 4] {
    if x < 0 || y < 0 || x >= image.width as i64 || y >= image.height as i64 {
        return [0.0; 4];
    }
    let offset = (y as usize * image.width as usize + x as usize) * 4;
    let p = &image.pixels[offset..offset + 4];
    let [r, g, b, a] = [p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32];
    match image.alpha {
        Canvas2DImageAlpha::Premultiplied => [r, g, b, a],
        Canvas2DImageAlpha::Unpremultiplied => {
            let scale = a / 255.0;
            [r * scale, g * scale, b * scale, a]
        }
    }
}

/// SkPremultiplyARGBInline's rounding of one channel.
fn Premultiply(channel: u8, alpha: u8) -> u8 {
    let product = channel as u32 * alpha as u32 + 128;
    ((product + (product >> 8)) >> 8) as u8
}

/// SkUnPreMultiply of one channel (round to nearest, clamped).
fn Unpremultiply(channel: u8, alpha: u8) -> u8 {
    if alpha == 0 {
        return 0;
    }
    ((channel as u32 * 255 + alpha as u32 / 2) / alpha as u32).min(255) as u8
}

/// One source pixel converted to `premultiplied` without resampling.
fn ConvertedAt(image: &Canvas2DImage, x: i64, y: i64, premultiplied: bool) -> [u8; 4] {
    if x < 0 || y < 0 || x >= image.width as i64 || y >= image.height as i64 {
        return [0; 4];
    }
    let offset = (y as usize * image.width as usize + x as usize) * 4;
    let p = &image.pixels[offset..offset + 4];
    let a = p[3];
    match (image.alpha, premultiplied) {
        (Canvas2DImageAlpha::Premultiplied, true) | (Canvas2DImageAlpha::Unpremultiplied, false) => {
            [p[0], p[1], p[2], a]
        }
        (Canvas2DImageAlpha::Unpremultiplied, true) => {
            [Premultiply(p[0], a), Premultiply(p[1], a), Premultiply(p[2], a), a]
        }
        (Canvas2DImageAlpha::Premultiplied, false) => {
            [Unpremultiply(p[0], a), Unpremultiply(p[1], a), Unpremultiply(p[2], a), a]
        }
    }
}

/// A premultiplied f32 sample stored as `premultiplied` RGBA8.
fn Store(sample: [f32; 4], premultiplied: bool) -> [u8; 4] {
    let byte = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    let a = byte(sample[3]);
    if premultiplied {
        return [
            byte(sample[0]).min(a),
            byte(sample[1]).min(a),
            byte(sample[2]).min(a),
            a,
        ];
    }
    if sample[3] <= 0.0 {
        return [0; 4];
    }
    let scale = 255.0 / sample[3];
    [
        byte(sample[0] * scale),
        byte(sample[1] * scale),
        byte(sample[2] * scale),
        a,
    ]
}

/// The source coordinate an oriented-space pixel reads
/// (ImageOrientation::TransformFromDefault inverted, EXIF 1..=8).
fn OrientedSourcePixel(
    orientation: SourceOrientation,
    width: i64,
    height: i64,
    x: i64,
    y: i64,
) -> (i64, i64) {
    match orientation {
        2 => (width - 1 - x, y),
        3 => (width - 1 - x, height - 1 - y),
        4 => (x, height - 1 - y),
        5 => (y, x),
        6 => (y, height - 1 - x),
        7 => (width - 1 - y, height - 1 - x),
        8 => (width - 1 - y, x),
        _ => (x, y),
    }
}

/// The frame of `source` turned upright for `orientation` (a copy; the
/// default orientation returns the frame itself).
fn ApplyOrientation(source: &Canvas2DImage, orientation: SourceOrientation) -> Option<Canvas2DImage> {
    if !(2..=8).contains(&orientation) {
        return Some(source.clone());
    }
    let (width, height) = if UsesWidthAsHeight(orientation) {
        (source.height, source.width)
    } else {
        (source.width, source.height)
    };
    let mut pixels = vec![0u8; (width as usize).checked_mul(height as usize)?.checked_mul(4)?];
    for y in 0..height as i64 {
        for x in 0..width as i64 {
            let (sx, sy) = OrientedSourcePixel(
                orientation,
                source.width as i64,
                source.height as i64,
                x,
                y,
            );
            let from = (sy as usize * source.width as usize + sx as usize) * 4;
            let to = (y as usize * width as usize + x as usize) * 4;
            pixels[to..to + 4].copy_from_slice(&source.pixels[from..from + 4]);
        }
    }
    Canvas2DImage::new(width, height, Arc::new(pixels.into()), source.alpha, source.origin_clean)
}

/// image_bitmap.cc ApplyTransformsFromOptions (:223-241) over
/// StaticBitmapImageTransform::Apply: the oriented source's `source_rect`
/// (transparent outside the source) drawn into a `dest_size` frame, flipped
/// vertically for flipY, stored premultiplied or not. Without a size change
/// the pixels are copied exactly; a resize samples nearest-neighbour for
/// "pixelated" and bilinearly otherwise (Rechrom samples "medium" and
/// "high" bilinearly too: no mipmapped / cubic resampler on this path).
fn ApplyTransformsFromOptions(source: &Canvas2DImage, options: &ParsedOptions) -> Option<Canvas2DImage> {
    let rect = options.source_rect;
    if rect.width <= 0 || rect.height <= 0 || options.dest_width == 0 || options.dest_height == 0 {
        return None;
    }
    let oriented = if options.orientation_from_image {
        ApplyOrientation(source, options.source_orientation)?
    } else {
        source.clone()
    };
    let (dw, dh) = (options.dest_width, options.dest_height);
    let len = (dw as usize).checked_mul(dh as usize)?.checked_mul(4)?;
    let premultiplied = options.premultiply_alpha;
    // The frame itself when nothing changes (no copy).
    if !options.flip_y
        && rect.x == 0
        && rect.y == 0
        && rect.width as u32 == oriented.width
        && rect.height as u32 == oriented.height
        && dw == oriented.width
        && dh == oriented.height
        && (oriented.alpha == Canvas2DImageAlpha::Premultiplied) == premultiplied
    {
        return Canvas2DImage::new(dw, dh, oriented.pixels.clone(), oriented.alpha, oriented.origin_clean);
    }
    let mut pixels = vec![0u8; len];
    let same_size = rect.width as u32 == dw && rect.height as u32 == dh;
    let scale_x = rect.width as f64 / dw as f64;
    let scale_y = rect.height as f64 / dh as f64;
    for oy in 0..dh {
        let target_row = if options.flip_y { dh - 1 - oy } else { oy };
        for ox in 0..dw {
            let value = if same_size {
                ConvertedAt(
                    &oriented,
                    rect.x as i64 + ox as i64,
                    rect.y as i64 + oy as i64,
                    premultiplied,
                )
            } else {
                let u = rect.x as f64 + (ox as f64 + 0.5) * scale_x;
                let v = rect.y as f64 + (oy as f64 + 0.5) * scale_y;
                if options.pixelated {
                    ConvertedAt(&oriented, u.floor() as i64, v.floor() as i64, premultiplied)
                } else {
                    Store(Bilinear(&oriented, u, v), premultiplied)
                }
            };
            let offset = (target_row as usize * dw as usize + ox as usize) * 4;
            pixels[offset..offset + 4].copy_from_slice(&value);
        }
    }
    let alpha = if premultiplied {
        Canvas2DImageAlpha::Premultiplied
    } else {
        Canvas2DImageAlpha::Unpremultiplied
    };
    Canvas2DImage::new(dw, dh, Arc::new(pixels.into()), alpha, oriented.origin_clean)
}

/// Bilinear sample at (`u`, `v`) (pixel centres at half-integers): a centre
/// outside the source is transparent; neighbours clamp to the source edge
/// (SkTileMode::kClamp under the fast src-rect constraint).
fn Bilinear(image: &Canvas2DImage, u: f64, v: f64) -> [f32; 4] {
    if u < 0.0 || v < 0.0 || u >= image.width as f64 || v >= image.height as f64 {
        return [0.0; 4];
    }
    let fx = u - 0.5;
    let fy = v - 0.5;
    let x0 = fx.floor();
    let y0 = fy.floor();
    let tx = (fx - x0) as f32;
    let ty = (fy - y0) as f32;
    let clamp_x = |x: f64| (x as i64).clamp(0, image.width as i64 - 1);
    let clamp_y = |y: f64| (y as i64).clamp(0, image.height as i64 - 1);
    let (xa, xb) = (clamp_x(x0), clamp_x(x0 + 1.0));
    let (ya, yb) = (clamp_y(y0), clamp_y(y0 + 1.0));
    let p00 = PremultipliedAt(image, xa, ya);
    let p10 = PremultipliedAt(image, xb, ya);
    let p01 = PremultipliedAt(image, xa, yb);
    let p11 = PremultipliedAt(image, xb, yb);
    let mut out = [0.0f32; 4];
    for c in 0..4 {
        let top = p00[c] + (p10[c] - p00[c]) * tx;
        let bottom = p01[c] + (p11[c] - p01[c]) * tx;
        out[c] = top + (bottom - top) * ty;
    }
    out
}

/// image_bitmap.cc MakeBlankImage (:243-256): a transparent black frame
/// of the crop (or resize) size.
pub fn MakeBlankImage(width: u32, height: u32) -> Option<Canvas2DImage> {
    let len = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(len).ok()?;
    pixels.resize(len, 0);
    Canvas2DImage::new(
        width,
        height,
        Arc::new(pixels.into()),
        Canvas2DImageAlpha::Premultiplied,
        true,
    )
}

/// ImageBitmap (image_bitmap.h): one immutable frame, or none once closed
/// or transferred (is_neutered_).
pub struct ImageBitmap {
    image: RefCell<Option<Canvas2DImage>>,
    is_neutered: Cell<bool>,
}

impl ImageBitmap {
    /// ImageBitmap(scoped_refptr<StaticBitmapImage>) (:503-506): a bitmap
    /// over an existing frame (transferToImageBitmap, a decoded Blob).
    pub fn FromImage(image: Canvas2DImage) -> Self {
        Self {
            image: RefCell::new(Some(image)),
            is_neutered: Cell::new(false),
        }
    }

    /// The per-source ImageBitmap constructors (:297-489): `source` is the
    /// source's current frame (CanvasImageSource::GetSourceImageForCanvas,
    /// ImageData's pixels, a decoded Blob, another bitmap) in its stored
    /// orientation `orientation`, its origin-clean flag already set. None
    /// when the destination would overflow or is empty (the bitmap then has
    /// no image, which FulfillImageBitmap rejects as "could not be
    /// allocated").
    pub fn Create(
        source: &Canvas2DImage,
        orientation: SourceOrientation,
        crop_rect: Option<ImageBitmapCropRect>,
        options: &ImageBitmapOptions,
    ) -> Option<Self> {
        let parsed = ParseOptions(options, crop_rect, (source.width, source.height), orientation);
        if DstBufferSizeHasOverflow(&parsed) {
            return None;
        }
        let image = ApplyTransformsFromOptions(source, &parsed)?;
        Some(Self::FromImage(image))
    }

    /// The bitmap of a source whose crop rect misses it entirely
    /// (ImageBitmap::CreateAsync's blank branch; also an empty source
    /// frame): transparent black of the destination size.
    pub fn CreateBlank(
        source_size: (u32, u32),
        crop_rect: Option<ImageBitmapCropRect>,
        options: &ImageBitmapOptions,
        origin_clean: bool,
    ) -> Option<Self> {
        let parsed = ParseOptions(options, crop_rect, source_size, 1);
        if DstBufferSizeHasOverflow(&parsed) {
            return None;
        }
        let mut image = MakeBlankImage(parsed.dest_width, parsed.dest_height)?;
        image.origin_clean = origin_clean;
        Some(Self::FromImage(image))
    }

    /// ImageBitmap::width (:578-584): 0 once closed.
    pub fn width(&self) -> u32 {
        self.image.borrow().as_ref().map_or(0, |image| image.width)
    }
    /// ImageBitmap::height (:586-592).
    pub fn height(&self) -> u32 {
        self.image.borrow().as_ref().map_or(0, |image| image.height)
    }
    /// ImageBitmap::IsNeutered.
    pub fn IsNeutered(&self) -> bool {
        self.is_neutered.get()
    }
    /// ImageBitmap::OriginClean.
    pub fn OriginClean(&self) -> bool {
        self.image.borrow().as_ref().is_none_or(|image| image.origin_clean)
    }
    /// ImageBitmap::BitmapImage: the frame, while the bitmap holds one.
    pub fn BitmapImage(&self) -> Option<Canvas2DImage> {
        self.image.borrow().clone()
    }
    /// ImageBitmap::close (:566-572).
    pub fn close(&self) {
        if self.image.borrow().is_none() || self.is_neutered.get() {
            return;
        }
        *self.image.borrow_mut() = None;
        self.is_neutered.set(true);
    }
    /// ImageBitmap::Transfer (:508-535): the frame leaves this bitmap,
    /// which is neutered. Other holders keep sharing the immutable pixels
    /// (Blink copies when the image has other references; an immutable
    /// `Arc` frame needs no copy).
    pub fn Transfer(&self) -> Option<Canvas2DImage> {
        if self.is_neutered.get() {
            return None;
        }
        let image = self.image.borrow_mut().take()?;
        self.is_neutered.set(true);
        Some(image)
    }
}
