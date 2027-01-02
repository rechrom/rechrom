#![feature(allocator_api)]
//! Renderer-neutral image identities and immutable content snapshots.
//! This crate owns no DOM, layout, paint engine, raster backend or scheduler.

// Chromium identifiers keep their source spelling.
#![allow(non_snake_case, non_camel_case_types)]

use std::{
    any::Any,
    fmt, io,
    sync::{
        atomic::{AtomicI32, Ordering},
        Arc,
    },
    time::Duration,
};

pub mod media_timing;

pub type ImageId = u64;

/// Decoder-owned CUR frame hotspot in image pixels. It remains independent of
/// a CSS cursor declaration's optional hotspot and image-set scale.
/// Source: ico_image_decoder.h:51-57; ico_image_decoder.cc:88-103,321-327.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageHotSpot {
    pub x: i32,
    pub y: i32,
}

/// Pixel alpha representation published by the concrete image decoder.
///
/// Source: third_party/blink/renderer/platform/image-decoders/image_frame.h
/// and webp/webp_image_decoder.cc:202-219. Chromium's WebP decoder can write
/// libwebp's premultiplied `MODE_rgbA`/`MODE_bgrA` pixels directly into an
/// ImageFrame, while other producers publish straight-alpha pixels. Keep this
/// producer fact explicit instead of re-premultiplying an already canonical
/// frame with a different rounding rule in Raster.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PaintImageAlphaType {
    #[default]
    Unpremultiplied,
    Premultiplied,
}

/// Borrowed, tightly packed RGBA8 rows. The owner retains the pixels
/// during a synchronous encode, including when it calls a host codec.
#[derive(Clone, Copy)]
pub struct Rgba8View<'a> {
    pub width: u32,
    pub height: u32,
    pub pixels: &'a [u8],
    pub alpha: PaintImageAlphaType,
}

/// Source: platform/graphics/image.h:268-280 and
/// platform/graphics/paint/paint_image.h:495-505.
#[repr(i32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageDecodingMode {
    #[default]
    kUnspecified = 0,
    kSync = 1,
    kAsync = 2,
}

/// Stable identity of the immutable image value used by Paint and compositor
/// image-animation state. Resource identity remains a separate concern: one
/// resource keeps this value while its decoded frame/content revision changes.
///
/// Source: cc/paint/paint_image.h:153,186,238;
/// cc/paint/paint_image.cc:38,46,105-107.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PaintImageId(pub i32);

impl PaintImageId {
    pub const INVALID: Self = Self(-2);

    pub fn allocate() -> Self {
        static NEXT: AtomicI32 = AtomicI32::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

impl Default for PaintImageId {
    fn default() -> Self {
        Self::INVALID
    }
}

/// Source: cc/paint/paint_image.h:217-218,471-476;
/// cc/paint/image_animation_count.h:29. Facts originate in the image producer,
/// not in a compositor registry or resource-id conversion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintImageAnimationType {
    Animated,
    Video,
    Static,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintImageCompletionState {
    Done,
    PartiallyDone,
}
pub const ANIMATION_NONE: i32 = -2;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaintImageAnimationInfo {
    pub animation_type: PaintImageAnimationType,
    pub repetition_count: i32,
    pub frame_count: usize,
}
impl PaintImageAnimationInfo {
    /// Called only when the real codec has proved that its input is a still
    /// image. Unknown encoded animation must never use this constructor.
    pub const fn confirmed_static() -> Self {
        Self {
            animation_type: PaintImageAnimationType::Static,
            repetition_count: ANIMATION_NONE,
            frame_count: 1,
        }
    }
    // Source: cc/paint/paint_image.cc:344-347.
    pub fn should_animate(&self) -> bool {
        self.animation_type == PaintImageAnimationType::Animated
            && self.repetition_count != ANIMATION_NONE
            && self.frame_count > 1
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaintImageMetadataUnavailable {
    ProducerFactsNotPublished,
    EncodedAnimationTimeline { format: &'static str },
}
impl fmt::Display for PaintImageMetadataUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ProducerFactsNotPublished => {
                write!(f, "image producer did not publish animation facts")
            }
            Self::EncodedAnimationTimeline { format } => {
                write!(f, "{format} image has no multi-frame/timeline owner")
            }
        }
    }
}
impl std::error::Error for PaintImageMetadataUnavailable {}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaintImageAnimationMetadata {
    Known(PaintImageAnimationInfo),
    Unavailable(PaintImageMetadataUnavailable),
}
impl Default for PaintImageAnimationMetadata {
    fn default() -> Self {
        Self::Unavailable(PaintImageMetadataUnavailable::ProducerFactsNotPublished)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaintImageMetadata {
    pub animation: PaintImageAnimationMetadata,
    pub completion_state: PaintImageCompletionState,
    pub is_multipart: bool,
}

/// The encoded image's EXIF orientation. Bitmap pixels remain in encoded
/// storage order so CSS `image-orientation: none` and `from-image` can select
/// independently at each use, matching Blink's ImageOrientation contract.
#[repr(u8)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ImageOrientation {
    #[default]
    kDefault = 1,
    kFlipHorizontal = 2,
    kRotate180 = 3,
    kFlipVertical = 4,
    kTranspose = 5,
    kRotate90 = 6,
    kTransverse = 7,
    kRotate270 = 8,
}

impl ImageOrientation {
    pub fn from_exif(value: u8) -> Self {
        match value {
            2 => Self::kFlipHorizontal,
            3 => Self::kRotate180,
            4 => Self::kFlipVertical,
            5 => Self::kTranspose,
            6 => Self::kRotate90,
            7 => Self::kTransverse,
            8 => Self::kRotate270,
            _ => Self::kDefault,
        }
    }

    pub fn exif(self) -> u8 {
        self as u8
    }

    pub fn uses_width_as_height(self) -> bool {
        matches!(
            self,
            Self::kTranspose | Self::kRotate90 | Self::kTransverse | Self::kRotate270
        )
    }

    pub fn oriented_size(self, width: f64, height: f64) -> (f64, f64) {
        if self.uses_width_as_height() {
            (height, width)
        } else {
            (width, height)
        }
    }
}

/// Immutable media frame storage published by the decoder before Paint or
/// compositor chooses a presentation path.
///
/// Source: media/base/video_frame.h and ui/gfx/color_space.h.  NV12 remains in
/// its decoded Y/UV planes for the accelerated TextureDrawQuad path.  The
/// software PaintImage is a separate fallback value; it must not replace this
/// producer color-space identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoPixelFormat {
    Nv12,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoColorPrimaries {
    Bt709,
    Smpte170M,
    Ebu3213E,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoTransferFunction {
    /// macOS maps kCVImageBufferTransferFunction_ITU_R_709_2 to Chromium's
    /// BT709_APPLE transfer first (a pure gamma 1.961 curve).
    Bt709Apple,
    /// gfx::ColorSpace::TransferID::BT709 (also SMPTE170M content), as the
    /// media pipeline's decoders tag SDR frames. ColorSpace::
    /// GetTransferFunction (ui/gfx/color_space.cc) renders it with the sRGB
    /// curve ("use the same transfer function as sRGB").
    Bt709,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoColorMatrix {
    Bt709,
    Smpte170M,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoColorRange {
    Limited,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoColorSpace {
    pub primaries: VideoColorPrimaries,
    pub transfer: VideoTransferFunction,
    pub matrix: VideoColorMatrix,
    pub range: VideoColorRange,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoFrameResource {
    pub width: u32,
    pub height: u32,
    pub orientation: ImageOrientation,
    pub format: VideoPixelFormat,
    pub color_space: VideoColorSpace,
    pub y_stride: usize,
    pub uv_stride: usize,
    pub y_plane: Arc<Vec<u8>>,
    pub uv_plane: Arc<Vec<u8>>,
}

/// One decode produces both the software painter's exact RGBA conversion
/// and the compositor's original NV12 planes, with the same orientation.
#[derive(Debug)]
pub struct VideoFramePixels {
    pub rgba8: Vec<u8>,
    pub resource: VideoFrameResource,
}

/// Immutable encoded bytes and MIME type in, owned pixels out. No document
/// or media timeline crosses onto the decoder's sequence.
pub type VideoFrameDecoder = dyn Fn(&[u8], &str) -> io::Result<VideoFramePixels> + Send + Sync;

impl VideoFrameResource {
    /// PaintCanvasVideoRenderer::ConvertVideoFrameToRGBPixels
    /// (media/renderers/paint_canvas_video_renderer.cc) for a CPU NV12
    /// frame: libyuv's NV12ToABGR with the frame's limited-range matrix
    /// (kYuvI601Constants for SMPTE 170M, kYuvH709Constants for BT.709),
    /// each chroma sample covering its 2x2 luma block. Returns opaque,
    /// unpremultiplied RGBA rows of `width * 4` bytes; None for an invalid
    /// frame.
    pub fn ConvertToRGBA(&self) -> Option<Vec<u8>> {
        if !self.Validate() {
            return None;
        }
        let (red_v, green_u, green_v, blue_u) = match self.color_space.matrix {
            VideoColorMatrix::Smpte170M => (1.596_f32, 0.391_f32, 0.813_f32, 2.018_f32),
            VideoColorMatrix::Bt709 => (1.793_f32, 0.213_f32, 0.533_f32, 2.112_f32),
        };
        let width = self.width as usize;
        let height = self.height as usize;
        let mut rgba = vec![255u8; width * height * 4];
        let clamp = |value: f32| value.round().clamp(0.0, 255.0) as u8;
        for row in 0..height {
            let luma = &self.y_plane[row * self.y_stride..row * self.y_stride + width];
            let chroma = &self.uv_plane[(row / 2) * self.uv_stride..];
            let out = &mut rgba[row * width * 4..(row + 1) * width * 4];
            for column in 0..width {
                let y = (f32::from(luma[column]) - 16.0) * 1.164;
                let u = f32::from(chroma[(column / 2) * 2]) - 128.0;
                let v = f32::from(chroma[(column / 2) * 2 + 1]) - 128.0;
                out[column * 4] = clamp(y + red_v * v);
                out[column * 4 + 1] = clamp(y - green_u * u - green_v * v);
                out[column * 4 + 2] = clamp(y + blue_u * u);
            }
        }
        Some(rgba)
    }

    pub fn Validate(&self) -> bool {
        let y_rows = self.height as usize;
        let uv_rows = y_rows.div_ceil(2);
        let uv_width = (self.width as usize).div_ceil(2).saturating_mul(2);
        self.width != 0
            && self.height != 0
            && self.format == VideoPixelFormat::Nv12
            && self.y_stride >= self.width as usize
            && self.uv_stride >= uv_width
            && self
                .y_stride
                .checked_mul(y_rows)
                .is_some_and(|length| length == self.y_plane.len())
            && self
                .uv_stride
                .checked_mul(uv_rows)
                .is_some_and(|length| length == self.uv_plane.len())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IntrinsicSize {
    pub width: u32,
    pub height: u32,
}

/// NaturalSizingInfo (core/layout/natural_sizing_info.h) of a document
/// (SVG) image, as SVGImage::GetNaturalDimensions (svg_image.cc:238-265,
/// over LayoutSVGRoot::UnscaledNaturalSizingInfo) reports it, in unzoomed
/// CSS pixels: a natural width / height only where the root `<svg>`
/// specifies an absolute one, and the natural aspect ratio (width and height,
/// else the viewBox) when there is one. A bitmap image has none: its
/// Image::Size is a fixed natural size (NaturalSizingInfo::MakeFixed).
///
/// This is the sizing Layout and Style consume (LayoutImageResource::
/// GetNaturalDimensions, StyleFetchedImage::GetNaturalSizingInfo /
/// ImageSize); the image's IntrinsicSize stays its default-object-size
/// concrete size, which only the document-image raster uses.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ImageNaturalSizing {
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub aspect_ratio: Option<(f64, f64)>,
}

#[allow(non_snake_case)]
impl ImageNaturalSizing {
    /// NaturalSizingInfo::IsNone (natural_sizing_info.h).
    pub fn IsNone(&self) -> bool {
        self.width.is_none() && self.height.is_none() && self.aspect_ratio.is_none()
    }

    /// ConcreteObjectSize (natural_sizing_info.cc:53-99, the CSS Images
    /// default sizing algorithm) of this sizing with its natural dimensions
    /// multiplied by `zoom`, against `default_object_size` (already in the
    /// zoomed space).
    pub fn ConcreteObjectSize(&self, zoom: f64, default_object_size: (f64, f64)) -> (f64, f64) {
        let ratio = self
            .aspect_ratio
            .filter(|(width, height)| *width > 0.0 && *height > 0.0);
        let width = self.width.map(|width| width * zoom);
        let height = self.height.map(|height| height * zoom);
        match (width, height, ratio) {
            (Some(width), Some(height), _) => (width, height),
            (Some(width), None, None) => (width, default_object_size.1),
            (Some(width), None, Some((rw, rh))) => (width, width * rh / rw),
            (None, Some(height), None) => (default_object_size.0, height),
            (None, Some(height), Some((rw, rh))) => (height * rw / rh, height),
            (None, None, Some((rw, rh))) => {
                // A contain constraint against the default object size.
                let solution_width = default_object_size.1 * rw / rh;
                if solution_width <= default_object_size.0 {
                    (solution_width, default_object_size.1)
                } else {
                    (default_object_size.0, default_object_size.0 * rh / rw)
                }
            }
            (None, None, None) => default_object_size,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ContainerKey {
    pub width: u32,
    pub height: u32,
    /// SVGImage::DrawInfo retains the float container before frame rounding.
    pub unrounded_size_bits: Option<[u64; 2]>,
    pub zoom_bits: u64,
    pub device_pixel_ratio_bits: u64,
    pub view_specification: String,
    pub preferred_color_scheme: u8,
    /// `true` when the embedding element's computed `color-scheme` selected
    /// this value. When false, the document preference still has to be
    /// supplied by the Page assembly root.
    pub preferred_color_scheme_is_explicit: bool,
}

impl ContainerKey {
    pub fn new(width: u32, height: u32, zoom: f64, device_pixel_ratio: f64) -> Self {
        Self {
            width,
            height,
            unrounded_size_bits: None,
            zoom_bits: zoom.to_bits(),
            device_pixel_ratio_bits: device_pixel_ratio.to_bits(),
            view_specification: String::new(),
            preferred_color_scheme: 0,
            preferred_color_scheme_is_explicit: false,
        }
    }

    /// SVGImageForContainer::Create (svg_image_for_container.h:65-86)
    /// and SVGImage::DrawInfo (svg_image.cc:267-281). The SVG root uses
    /// the fractional container, while LocalFrameView uses its rounded
    /// viewport. Two different roots can share the same frame dimensions.
    pub fn FromTargetSize(
        target_size: (f32, f32),
        zoom: f32,
        device_pixel_ratio: f64,
    ) -> Self {
        let inverse_zoom = 1.0_f32 / zoom;
        let width = target_size.0 * inverse_zoom;
        let height = target_size.1 * inverse_zoom;
        let rounded = |v: f32| v.round().max(0.0) as i32 as u32;
        let mut key = Self::new(
            rounded(width),
            rounded(height),
            f64::from(zoom),
            device_pixel_ratio,
        );
        key.unrounded_size_bits = Some([f64::from(width).to_bits(), f64::from(height).to_bits()]);
        key
    }

    pub fn unrounded_size(&self) -> (f64, f64) {
        self.unrounded_size_bits
            .map_or((f64::from(self.width), f64::from(self.height)), |bits| {
                (f64::from_bits(bits[0]), f64::from_bits(bits[1]))
            })
    }
    pub fn zoom(&self) -> f64 {
        f64::from_bits(self.zoom_bits)
    }

    pub fn device_pixel_ratio(&self) -> f64 {
        f64::from_bits(self.device_pixel_ratio_bits)
    }
}

/// Type-erased immutable recording. Implementations contain paint data only;
/// the retained document and its timeline stay in the document-image owner.
pub trait DocumentPaintRecord: Any + Send + Sync {
    fn as_any(&self) -> &dyn Any;
}

impl<T: Any + Send + Sync> DocumentPaintRecord for T {
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Downcast the erased payload rather than the `Arc` wrapper. The blanket
/// implementation above also applies to `Arc<dyn DocumentPaintRecord>`, so a
/// direct `record.as_any()` observes the wrapper and cannot recover the
/// producer's concrete record.
pub fn downcast_document_paint_record<T: Any>(record: &Arc<dyn DocumentPaintRecord>) -> Option<&T> {
    let payload = record.as_ref().as_any();
    payload.downcast_ref::<T>().or_else(|| {
        payload
            .downcast_ref::<Arc<T>>()
            .map(|record| record.as_ref())
    })
}

#[derive(Clone)]
pub struct DocumentPaintVariant {
    pub container_key: ContainerKey,
    pub record: Arc<dyn DocumentPaintRecord>,
}

#[derive(Clone, Default)]
pub struct DocumentPaintContent {
    variants: Vec<DocumentPaintVariant>,
    /// SVGImage::GetNaturalDimensions of the producing document image,
    /// published with its records (`None` for producers that publish none).
    natural_sizing: Option<ImageNaturalSizing>,
}

impl DocumentPaintContent {
    pub fn new(container_key: ContainerKey, record: Arc<dyn DocumentPaintRecord>) -> Self {
        Self {
            variants: vec![DocumentPaintVariant {
                container_key,
                record,
            }],
            natural_sizing: None,
        }
    }

    /// The producer's natural sizing (DocumentImageFrame::natural_sizing).
    pub fn with_natural_sizing(mut self, natural_sizing: Option<ImageNaturalSizing>) -> Self {
        self.natural_sizing = natural_sizing;
        self
    }

    pub fn natural_sizing(&self) -> Option<ImageNaturalSizing> {
        self.natural_sizing
    }

    pub fn with_variant(
        &self,
        container_key: ContainerKey,
        record: Arc<dyn DocumentPaintRecord>,
    ) -> Self {
        let mut variants = self.variants.clone();
        if let Some(variant) = variants
            .iter_mut()
            .find(|variant| variant.container_key == container_key)
        {
            variant.record = record;
        } else {
            variants.push(DocumentPaintVariant {
                container_key,
                record,
            });
        }
        Self {
            variants,
            natural_sizing: self.natural_sizing,
        }
    }

    pub fn record_for(
        &self,
        container_key: &ContainerKey,
    ) -> Option<&Arc<dyn DocumentPaintRecord>> {
        self.exact_record_for(container_key)
    }

    pub fn exact_record_for(
        &self,
        container_key: &ContainerKey,
    ) -> Option<&Arc<dyn DocumentPaintRecord>> {
        self.variants
            .iter()
            .find(|variant| &variant.container_key == container_key)
            .map(|variant| &variant.record)
    }

    pub fn variants(&self) -> &[DocumentPaintVariant] {
        &self.variants
    }
}

impl fmt::Debug for DocumentPaintContent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DocumentPaintContent")
            .field("variant_count", &self.variants.len())
            .finish()
    }
}

impl PartialEq for DocumentPaintContent {
    fn eq(&self, other: &Self) -> bool {
        self.variants.len() == other.variants.len()
            && self.natural_sizing == other.natural_sizing
            && self.variants.iter().zip(&other.variants).all(|(a, b)| {
                a.container_key == b.container_key && (Arc::ptr_eq(&a.record, &b.record))
            })
    }
}

/// The response body shared by ImageResourceContent, the decode job and
/// PaintImage. The resource allocator follows the last immutable reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodedImageData(
    Arc<Vec<u8, memory_allocator::MemoryAllocator>, memory_allocator::MemoryAllocator>,
);

impl EncodedImageData {
    pub fn new_in(bytes: Vec<u8>, owner: &memory_allocator::MemoryAllocator) -> Self {
        Self(Arc::new_in(owner.adopt_vec(bytes), owner.clone()))
    }
}

impl From<Vec<u8>> for EncodedImageData {
    fn from(bytes: Vec<u8>) -> Self {
        Self::new_in(bytes, &Default::default())
    }
}

impl std::ops::Deref for EncodedImageData {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.0.as_slice()
    }
}

/// Pixel storage retains its original owner through decode, raster and
/// discardable-memory leases.
pub use memory_allocator::ByteBuffer as PixelBuffer;

/// Blink BitmapImage::CreatePaintImage (bitmap_image.cc:146-164) and
/// DeferredImageDecoder::CreateGenerator (deferred_image_decoder.cc:119-167).
/// The immutable producer survives a draw. Its default frame lives
/// only as long as readers hold it, even when the document stays alive.
pub struct PaintImageGenerator {
    allocator: memory_allocator::MemoryAllocator,
    frame_count: usize,
    decode_into: Option<Box<dyn Fn(IntrinsicSize, usize, &mut [u8]) -> io::Result<()> + Send + Sync>>,
    full_size: IntrinsicSize,
    supported_sizes: Box<[IntrinsicSize]>,
    decode: Box<dyn Fn(IntrinsicSize, usize) -> io::Result<Arc<PixelBuffer>> + Send + Sync>,
    pixels: std::sync::Mutex<std::sync::Weak<PixelBuffer>>,
    opaque: bool,
}

impl PaintImageGenerator {
    pub fn new(
        opaque: bool,
        full_size: IntrinsicSize,
        supported_sizes: Vec<IntrinsicSize>,
        frame_count: usize,
        decode: impl Fn(IntrinsicSize, usize) -> io::Result<Arc<PixelBuffer>> + Send + Sync + 'static,
    ) -> Self {
        Self {
            full_size,
            frame_count,
            allocator: Default::default(),
            decode_into: None,
            supported_sizes: supported_sizes.into_boxed_slice(),
            decode: Box::new(decode),
            pixels: Default::default(),
            opaque,
        }
    }

    /// Blink decoding_image_generator.cc:153-206. The resource supplies
    /// its storage owner independently of any cache using the generator.
    pub fn with_destination(
        mut self,
        allocator: memory_allocator::MemoryAllocator,
        decode: impl Fn(IntrinsicSize, usize, &mut [u8]) -> io::Result<()> + Send + Sync + 'static,
    ) -> Self {
        self.allocator = allocator;
        self.decode_into = Some(Box::new(decode));
        self
    }

    pub fn FrameCount(&self) -> usize {
        self.frame_count
    }

    pub fn allocator(&self) -> &memory_allocator::MemoryAllocator {
        &self.allocator
    }

    // Blink image_frame_generator.cc:318-327. Both axes must fit.
    pub fn GetSupportedDecodeSize(&self, requested: IntrinsicSize) -> IntrinsicSize {
        self.supported_sizes
            .iter()
            .copied()
            .find(|s| s.width >= requested.width && s.height >= requested.height)
            .unwrap_or(self.full_size)
    }

    // Blink decoding_image_generator.cc:162-164. The compositor's per-size
    // DecodeSlot shares the reduced result. Never publish it as the original
    // frame seen by Canvas, layout, or another mip.
    pub fn GetPixelsForSize(&self, size: IntrinsicSize, index: usize) -> io::Result<Arc<PixelBuffer>> {
        self.CheckFrame(size, index)?;
        if size == self.full_size && index == 0 {
            return self.GetPixels();
        }
        (self.decode)(size, index)
    }

    fn CheckFrame(&self, size: IntrinsicSize, index: usize) -> io::Result<()> {
        if index >= self.frame_count || size.width == 0 || size.height == 0
            || size.width > self.full_size.width || size.height > self.full_size.height
            || (size != self.full_size && self.GetSupportedDecodeSize(size) != size)
        {
            return Err(io::ErrorKind::Unsupported.into());
        }
        Ok(())
    }

    pub fn GetPixelsInto(&self, size: IntrinsicSize, index: usize, target: &mut [u8]) -> io::Result<()> {
        self.CheckFrame(size, index)?;
        let bytes = (size.width as usize)
            .checked_mul(size.height as usize)
            .and_then(|n| n.checked_mul(4));
        if bytes != Some(target.len()) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let copy = |source: &[u8], dst: &mut [u8]| {
            if source.len() != dst.len() {
                return Err(io::ErrorKind::InvalidData.into());
            }
            dst.copy_from_slice(source);
            Ok(())
        };
        let Some(decode) = &self.decode_into else {
            return copy(&self.GetPixelsForSize(size, index)?[..], target);
        };
        if size != self.full_size || index != 0 {
            return decode(size, index, target);
        }
        // A Canvas reader may already have the original RGBA frame. Never
        // publish the caller's buffer here: cc converts it to native N32.
        let pixels = self.pixels.lock().unwrap();
        if let Some(frame) = pixels.upgrade() {
            return copy(&frame, target);
        }
        decode(size, index, target)
    }

    // image_frame_generator.cc: DecodeAndScale. Serialize only readers of
    // this producer. Failed decodes are not published and can be retried.
    pub fn GetPixels(&self) -> io::Result<Arc<PixelBuffer>> {
        let mut pixels = self.pixels.lock().unwrap();
        if let Some(frame) = pixels.upgrade() {
            return Ok(frame);
        }
        let frame = (self.decode)(self.full_size, 0)?;
        *pixels = Arc::downgrade(&frame);
        Ok(frame)
    }
}

#[derive(Clone)]
pub enum PaintImageContent {
    Generated(Arc<PaintImageGenerator>),
    Bitmap(Arc<PixelBuffer>),
    Document(Arc<DocumentPaintContent>),
}

impl PaintImageContent {
    pub fn bitmap(bytes: Vec<u8>) -> Self {
        Self::Bitmap(Arc::new(bytes.into()))
    }
}

/// A received frame. Indexed generators provide its pixels on demand.
/// Source: cc/paint/paint_image_generator.h: FrameMetadata/GetPixels and
/// cc/paint/paint_image.cc: GetSkImageForFrame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaintImageFrame {
    pub duration: Duration,
    pub pixels: Option<Arc<PixelBuffer>>,
}

impl Default for PaintImageContent {
    fn default() -> Self {
        Self::Bitmap(Arc::default())
    }
}

impl fmt::Debug for PaintImageContent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Generated(_) => formatter.write_str("Generated"),
            Self::Bitmap(pixels) => formatter
                .debug_tuple("Bitmap")
                .field(&format_args!("{} bytes", pixels.len()))
                .finish(),
            Self::Document(record) => formatter.debug_tuple("Document").field(record).finish(),
        }
    }
}

impl PartialEq for PaintImageContent {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Generated(a), Self::Generated(b)) => Arc::ptr_eq(a, b),
            (Self::Bitmap(a), Self::Bitmap(b)) => Arc::ptr_eq(a, b) || a == b,
            (Self::Document(a), Self::Document(b)) => Arc::ptr_eq(a, b) || a == b,
            _ => false,
        }
    }
}

#[derive(Clone)]
pub struct DocumentImageFrame {
    pub resource_id: ImageId,
    pub revision: u64,
    /// Source: SVGImage::PopulatePaintRecordForCurrentFrameForContainer and
    /// Image::CreatePaintImageBuilder publish these from the document owner.
    pub animation_info: PaintImageAnimationInfo,
    pub completion_state: PaintImageCompletionState,
    /// The default-object-size concrete size (SVGImage::intrinsic_size_
    /// resolved against 300x150): the raster record's source space.
    pub intrinsic_size: IntrinsicSize,
    /// SVGImage::GetNaturalDimensions: the sizing Layout and Style use.
    pub natural_sizing: Option<ImageNaturalSizing>,
    pub container_key: ContainerKey,
    pub record: Arc<dyn DocumentPaintRecord>,
}

/// Immutable image snapshot shared by Layout, Paint, and the compositor.
/// Resource identity remains stable while `revision` and frame content move.
// cpp: layoutng/internal/layout_input.h:1054-1064
#[derive(Clone, Debug, PartialEq)]
pub struct PaintImage {
    pub id: u64,
    /// cc::PaintImage::Id, allocated once for the immutable image value.
    pub paint_image_id: PaintImageId,
    pub compositor_metadata: Result<PaintImageMetadata, PaintImageMetadataUnavailable>,
    pub revision: u64,
    pub width: u32,
    pub height: u32,
    pub resolution_scale: f64,
    /// Parsed positive Content-DPR response header. This response-owned fact
    /// overrides candidate density only at an HTML image use.
    pub content_dpr: Option<f64>,
    /// ImageResourceContent::IsCorsSameOrigin() for this immutable response.
    /// Cross-origin no-CORS images remain drawable normally but are suppressed
    /// when PaintInfo requests a privacy-preserving subtree.
    pub is_cors_same_origin: bool,
    /// Pixels remain in storage order; each CSS use decides whether to honor
    /// the encoded orientation.
    pub orientation: ImageOrientation,
    /// BitmapImage::GetHotSpot forwards the selected decoder frame's value.
    pub hot_spot: Option<ImageHotSpot>,
    /// Alpha representation of bitmap content and every bitmap animation
    /// frame. Document images produce their own raster pixels and keep the
    /// default straight-alpha representation.
    pub alpha_type: PaintImageAlphaType,
    /// PaintImage::IsLazyGenerated for the concrete producer allocation.
    /// Encoded/network bitmaps retain generator semantics even when this
    /// renderer's immutable transport has already published decoded bytes.
    pub is_lazy_generated: bool,
    /// Original immutable encoded bytes retained by BitmapImage's generator.
    /// The software decode cache may ask the codec for a supported reduced
    /// allocation before falling back to scaling the full decoded frame.
    pub encoded_data: Option<EncodedImageData>,
    pub document_container_key: Option<ContainerKey>,
    pub content: PaintImageContent,
    /// Present only for multi-frame bitmap images. The storage belongs to the
    /// same immutable PaintImage value as the default frame in `content`.
    pub animation_frames: Option<Arc<Vec<PaintImageFrame>>>,
}

impl Default for PaintImage {
    fn default() -> Self {
        Self {
            id: 0,
            paint_image_id: PaintImageId::default(),
            compositor_metadata: Err(PaintImageMetadataUnavailable::ProducerFactsNotPublished),
            revision: 0,
            width: 0,
            height: 0,
            resolution_scale: 1.0,
            content_dpr: None,
            is_cors_same_origin: false,
            orientation: ImageOrientation::default(),
            hot_spot: None,
            alpha_type: PaintImageAlphaType::default(),
            is_lazy_generated: false,
            encoded_data: None,
            document_container_key: None,
            content: PaintImageContent::default(),
            animation_frames: None,
        }
    }
}

#[allow(non_snake_case)]
impl PaintImage {
    /// Update producer facts without changing the immutable transport kind.
    pub fn UpdateDocumentFrameMetadata(&mut self, frame: &DocumentImageFrame) {
        if let Ok(metadata) = &mut self.compositor_metadata {
            metadata.animation = PaintImageAnimationMetadata::Known(frame.animation_info);
            metadata.completion_state = frame.completion_state;
        }
    }

    pub fn CompositorMetadata(
        &self,
    ) -> Result<&PaintImageMetadata, &PaintImageMetadataUnavailable> {
        self.compositor_metadata.as_ref()
    }

    pub fn ShouldAnimate(&self) -> Result<bool, &PaintImageMetadataUnavailable> {
        match &self.CompositorMetadata()?.animation {
            PaintImageAnimationMetadata::Known(info) => Ok(info.should_animate()),
            PaintImageAnimationMetadata::Unavailable(error) => Err(error),
        }
    }

    /// Image::MaybeAnimated is deliberately more conservative than the
    /// compositor's ShouldAnimate decision. Unknown producer metadata may
    /// still change between paint invalidation and diagnostic repaint.
    pub fn MaybeAnimated(&self) -> bool {
        match &self.compositor_metadata {
            Ok(metadata) => match &metadata.animation {
                PaintImageAnimationMetadata::Known(info) => {
                    info.animation_type == PaintImageAnimationType::Animated
                }
                PaintImageAnimationMetadata::Unavailable(_) => true,
            },
            Err(_) => true,
        }
    }

    pub fn IsLazyGenerated(&self) -> bool {
        self.is_lazy_generated || !matches!(&self.content, PaintImageContent::Bitmap(_))
    }

    pub fn IsComplete(&self) -> Result<bool, &PaintImageMetadataUnavailable> {
        Ok(self.CompositorMetadata()?.completion_state == PaintImageCompletionState::Done)
    }

    pub fn IsMultipart(&self) -> Result<bool, &PaintImageMetadataUnavailable> {
        Ok(self.CompositorMetadata()?.is_multipart)
    }

    /// ImageResourceContent::ForceOrientationIfNecessary: opaque-origin
    /// images always respect EXIF to avoid exposing protected pixel layout.
    pub fn ForceOrientationIfNecessary(&self, requested: bool) -> bool {
        !self.is_cors_same_origin || requested
    }
    pub fn KnownToBeOpaque(&self) -> bool {
        match &self.content {
            PaintImageContent::Generated(generator) => generator.opaque,
            PaintImageContent::Bitmap(pixels) => pixels.chunks_exact(4).all(|p| p[3] == 255),
            PaintImageContent::Document(_) => false,
        }
    }

    /// Acquire a strong reference for the duration of a pixel read. Metadata
    /// checks and catalog enumeration must never trigger a decode.
    pub fn AcquireBitmapPixels(&self) -> io::Result<Arc<PixelBuffer>> {
        match &self.content {
            PaintImageContent::Generated(generator) => generator.GetPixels(),
            PaintImageContent::Bitmap(pixels) => Ok(pixels.clone()),
            PaintImageContent::Document(_) => Err(io::Error::other("document image has no bitmap")),
        }
    }

    /// Only permanently backed bitmaps have a borrowable pixel slice.
    pub fn BitmapPixels(&self) -> Option<&Arc<PixelBuffer>> {
        match &self.content {
            PaintImageContent::Bitmap(pixels) => Some(pixels),
            PaintImageContent::Generated(_) | PaintImageContent::Document(_) => None,
        }
    }

    pub fn BitmapFramePixels(&self, frame_index: usize) -> Option<&Arc<PixelBuffer>> {
        match &self.animation_frames {
            Some(frames) => frames.get(frame_index)?.pixels.as_ref(),
            None if frame_index == 0 => self.BitmapPixels(),
            None => None,
        }
    }

    pub fn BitmapAnimationFrames(&self) -> Option<&[PaintImageFrame]> {
        self.animation_frames.as_deref().map(Vec::as_slice)
    }

    pub fn IsDocumentImage(&self) -> bool {
        matches!(self.content, PaintImageContent::Document(_))
    }

    /// Source coordinates shared by Paint and the recorded image draw.
    /// Keep the full resource rect for image-space crops. If an SVG has
    /// an empty intrinsic rect, its concrete viewport is the source space
    /// (SVGImageForContainer::SizeWithConfigAsFloat, cc:83-85). This does
    /// not change the resource dimensions exposed to DOM or Layout.
    pub fn SourceSizeForContainer(&self, container: Option<&ContainerKey>) -> (f64, f64) {
        if (self.width == 0 || self.height == 0) && self.IsDocumentImage() {
            if let Some(key) = container {
                let (w, h) = key.unrounded_size();
                return (w * key.zoom(), h * key.zoom());
            }
        }
        (f64::from(self.width), f64::from(self.height))
    }

    /// SVGImage::GetNaturalDimensions of a document image (`None` for a
    /// bitmap, whose width / height are its fixed natural size).
    pub fn DocumentNaturalSizing(&self) -> Option<ImageNaturalSizing> {
        match &self.content {
            PaintImageContent::Document(content) => content.natural_sizing(),
            PaintImageContent::Bitmap(_) | PaintImageContent::Generated(_) => None,
        }
    }
}

#[cfg(test)]
mod paint_image_animation_tests {
    use super::*;

    #[test]
    fn maybe_animated_is_conservative_when_producer_facts_are_unavailable() {
        assert!(PaintImage::default().MaybeAnimated());
        let static_image = PaintImage {
            compositor_metadata: Ok(PaintImageMetadata {
                animation: PaintImageAnimationMetadata::Known(
                    PaintImageAnimationInfo::confirmed_static(),
                ),
                completion_state: PaintImageCompletionState::Done,
                is_multipart: false,
            }),
            ..Default::default()
        };
        assert!(!static_image.MaybeAnimated());
        let animated_image = PaintImage {
            compositor_metadata: Ok(PaintImageMetadata {
                animation: PaintImageAnimationMetadata::Known(PaintImageAnimationInfo {
                    animation_type: PaintImageAnimationType::Animated,
                    repetition_count: 0,
                    frame_count: 2,
                }),
                completion_state: PaintImageCompletionState::Done,
                is_multipart: false,
            }),
            ..Default::default()
        };
        assert!(animated_image.MaybeAnimated());
    }

    #[test]
    fn pixel_capacity_stays_charged_until_the_last_lease() {
        let owner = memory_allocator::MemoryAllocator::new("ImagePixels");
        let mut data = Vec::with_capacity(80);
        data.resize(16, 255);
        let capacity = data.capacity();
        let ptr = data.as_ptr();
        let image = PaintImage {
            content: PaintImageContent::Bitmap(Arc::new(PixelBuffer::new_in(data, &owner))),
            ..Default::default()
        };
        let mut lease = image.BitmapPixels().unwrap().clone();
        assert_eq!(lease.as_ptr(), ptr);
        assert_eq!(owner.stats().unwrap().live_bytes, capacity);
        let scaled = lease.derived(vec![0; 12]);
        assert_eq!(scaled.as_slice(), &[0; 12]);
        assert_eq!(owner.stats().unwrap().live_bytes, capacity + scaled.capacity());
        drop(scaled);
        // A consumer mutating a shared frame owns an independent allocation.
        Arc::make_mut(&mut lease)[0] = 0;
        assert_eq!(image.BitmapPixels().unwrap()[0], 255);
        assert_eq!(owner.stats().unwrap().live_bytes, capacity + lease.capacity());
        drop(image);
        assert_eq!(owner.stats().unwrap().live_bytes, lease.capacity());
        std::thread::spawn(move || drop(lease)).join().unwrap();
        assert_eq!(owner.stats().unwrap().live_bytes, 0);
    }

    #[test]
    fn generated_frame_releases_pixels_while_the_document_survives() {
        let owner = memory_allocator::MemoryAllocator::new("ImagePixels");
        let pixels = owner.clone();
        let calls = Arc::new(AtomicI32::new(0));
        let decodes = calls.clone();
        let size = IntrinsicSize { width: 1, height: 1 };
        let generator = PaintImageGenerator::new(true, size, Vec::new(), 1, move |_, _| {
            decodes.fetch_add(1, Ordering::Relaxed);
            Ok(Arc::new(PixelBuffer::new_in(vec![1, 2, 3, 255], &pixels)))
        });
        let image = PaintImage {
            width: 1,
            height: 1,
            content: PaintImageContent::Generated(Arc::new(generator)),
            ..Default::default()
        };
        let snapshot = image.clone();
        assert!(snapshot.KnownToBeOpaque());
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        let first = image.AcquireBitmapPixels().unwrap();
        let second = snapshot.AcquireBitmapPixels().unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        let weak = Arc::downgrade(&first);
        drop(first);
        assert_eq!(owner.stats().unwrap().live_bytes, 4);
        drop(second);
        assert!(weak.upgrade().is_none());
        assert_eq!(owner.stats().unwrap().live_bytes, 0);
        assert_eq!(
            snapshot.AcquireBitmapPixels().unwrap().as_slice(),
            &[1, 2, 3, 255]
        );
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        assert_eq!(owner.stats().unwrap().live_bytes, 0);
    }

    #[test]
    fn destination_decode_never_publishes_the_n32_target_as_raw_rgba() {
        let owner = memory_allocator::MemoryAllocator::new("ImagePixels");
        let size = IntrinsicSize { width: 1, height: 1 };
        let calls = Arc::new(AtomicI32::new(0));
        let writes = calls.clone();
        let generator = PaintImageGenerator::new(true, size, Vec::new(), 1, |_, _| {
            Ok(Arc::new(vec![1, 2, 3, 255].into()))
        }).with_destination(owner.clone(), move |_, _, target| {
            writes.fetch_add(1, Ordering::Relaxed);
            target.copy_from_slice(&[1, 2, 3, 255]);
            Ok(())
        });
        assert!(generator.GetPixelsInto(size, 0, &mut [0; 3]).is_err());
        let mut target = PixelBuffer::try_zeroed_in(4, generator.allocator()).unwrap();
        generator.GetPixelsInto(size, 0, &mut target).unwrap();
        assert_eq!(target.as_slice(), &[1, 2, 3, 255]);
        target.swap(0, 2);
        let raw = generator.GetPixels().unwrap();
        assert_eq!(raw.as_slice(), &[1, 2, 3, 255]);
        generator.GetPixelsInto(size, 0, &mut target).unwrap();
        assert_eq!(target.as_slice(), raw.as_slice());
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert_eq!(owner.stats().unwrap().live_bytes, 4);
    }

    #[test]
    fn reduced_decode_cannot_replace_a_live_original() {
        let size = |width, height| IntrinsicSize { width, height };
        let full = size(16, 8);
        let half = size(8, 4);
        let generator = PaintImageGenerator::new(
            true,
            full,
            vec![size(4, 2), half],
            1,
            |s, _| Ok(Arc::new(vec![0; (s.width * s.height * 4) as usize].into())),
        );
        assert_eq!(generator.GetSupportedDecodeSize(size(4, 3)), half);
        assert_eq!(generator.GetSupportedDecodeSize(size(9, 4)), full);
        assert!(generator.GetPixelsForSize(size(4, 3), 0).is_err());
        let original = generator.GetPixels().unwrap();
        let reduced = generator.GetPixelsForSize(half, 0).unwrap();
        assert_eq!(reduced.len(), 8 * 4 * 4);
        assert_eq!(original.len(), 16 * 8 * 4);
        assert!(Arc::ptr_eq(&generator.GetPixels().unwrap(), &original));
    }

    #[test]
    fn lazy_generation_is_a_producer_fact_for_bitmap_content() {
        let eager = PaintImage {
            content: PaintImageContent::bitmap(vec![0; 4]),
            ..Default::default()
        };
        assert!(!eager.IsLazyGenerated());
        let lazy = PaintImage {
            is_lazy_generated: true,
            ..eager
        };
        assert!(lazy.IsLazyGenerated());
        let document = PaintImage {
            content: PaintImageContent::Document(Arc::new(DocumentPaintContent::new(
                ContainerKey::new(1, 1, 1., 1.),
                Arc::new(()) as Arc<dyn DocumentPaintRecord>,
            ))),
            ..Default::default()
        };
        assert!(document.IsLazyGenerated());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageResourceChange {
    Content {
        id: ImageId,
        revision: u64,
    },
    IntrinsicSize {
        id: ImageId,
        revision: u64,
        size: IntrinsicSize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MutationCause {
    pub begin_frame_sequence: u64,
}

#[derive(Clone)]
pub enum DocumentImageMutation {
    SetContainer {
        container: ContainerKey,
    },
    AdvanceTimeline {
        frame_time: Duration,
        begin_frame_sequence: u64,
    },
    SetPreferredColorScheme {
        scheme: u8,
    },
}

#[derive(Clone)]
pub enum DocumentImageEffect {
    FrameChanged {
        frame: Arc<DocumentImageFrame>,
        cause: MutationCause,
    },
    IntrinsicSizeChanged {
        resource_id: ImageId,
        revision: u64,
        size: IntrinsicSize,
        cause: MutationCause,
    },
    RequestBeginFrame,
}

pub trait DocumentImage {
    fn apply_mutation(
        &mut self,
        mutation: DocumentImageMutation,
    ) -> io::Result<Vec<DocumentImageEffect>>;
    fn has_active_animation(&self) -> bool;
    fn concrete_image_size(
        &self,
        _multiplier: f32,
        _default_size: (f32, f32),
    ) -> io::Result<Option<(f32, f32)>> {
        Ok(None)
    }
    fn frame_for_container(
        &mut self,
        _request: DocumentImageBitmapRequest,
    ) -> io::Result<DocumentImageBitmapFrame> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "document image container frame is not implemented",
        ))
    }
}

pub struct CreatedDocumentImage {
    pub initial_frame: Arc<DocumentImageFrame>,
    pub image: Box<dyn DocumentImage>,
    pub effects: Vec<DocumentImageEffect>,
}

pub trait DocumentImageDecoder {
    fn can_decode(&self, bytes: &[u8], mime_type: &str) -> bool;
    fn create(
        &mut self,
        resource_id: ImageId,
        bytes: &[u8],
        mime_type: &str,
        container: &ContainerKey,
    ) -> io::Result<CreatedDocumentImage>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_container_identity_preserves_subpixel_layout_size() {
        let first = ContainerKey::FromTargetSize((93.0, 106.0), 1.0, 2.0);
        let second = ContainerKey::FromTargetSize((93.0, 106.390625), 1.0, 2.0);
        assert_eq!((first.width, first.height), (second.width, second.height));
        assert_ne!(first, second);
        assert_eq!(second.unrounded_size(), (93.0, 106.390625));
        let zoomed = ContainerKey::FromTargetSize((186.0, 212.78125), 2.0, 2.0);
        assert_eq!(zoomed.unrounded_size(), second.unrounded_size());
        assert_eq!((zoomed.width, zoomed.height), (93, 106));
        assert_ne!(second, zoomed);
    }

    #[test]
    fn document_record_downcast_reaches_the_erased_payload() {
        struct Record;
        let record: Arc<dyn DocumentPaintRecord> = Arc::new(Record);
        assert!(downcast_document_paint_record::<Record>(&record).is_some());
        let nested: Arc<dyn DocumentPaintRecord> = Arc::new(Arc::new(Record));
        assert!(downcast_document_paint_record::<Record>(&nested).is_some());
    }

    #[test]
    fn paint_image_default_keeps_resource_facts_unpublished() {
        let image = PaintImage::default();
        assert_eq!(image.paint_image_id, PaintImageId::INVALID);
        assert_eq!(
            image.CompositorMetadata(),
            Err(&PaintImageMetadataUnavailable::ProducerFactsNotPublished)
        );
        assert!(image.BitmapPixels().is_some());
    }
}

/// Immutable display-oriented, straight-alpha bitmap published by an image
/// conversion/raster producer. Consumers borrow pixels and retain this owner;
/// they never receive a mutable bitmap or the producing SVG document.
#[derive(Clone)]
pub struct ImmutableImageBitmap {
    pub width: u32,
    pub height: u32,
    pub rgba8: Arc<PixelBuffer>,
}

/// SVGImageForContainer::Create arguments from EventHandler::SelectCursor.
/// Size is in device pixels; zoom is the outer image's device scale factor.
/// The original SVG image retains its view specification and isolated document.
#[derive(Clone, Copy, Debug)]
pub struct DocumentImageBitmapRequest {
    pub width: f32,
    pub height: f32,
    pub zoom: f32,
    pub preferred_color_scheme: u8,
}
pub struct DocumentImageBitmapFrame {
    pub frame: Arc<DocumentImageFrame>,
    pub width: u32,
    pub height: u32,
}
/// Injected replay/conversion service. It cannot access the live SVG document.
pub trait ImageBitmapRasterizer {
    fn Bitmap(&self, image: &PaintImage) -> io::Result<ImmutableImageBitmap>;
    fn Document(&self, frame: &DocumentImageBitmapFrame) -> io::Result<ImmutableImageBitmap>;
}
/// One live image producer identity, shared by its canonical resource content.
pub trait ImageBitmapProvider {
    fn ConcreteImageSize(
        &self,
        image: &PaintImage,
        multiplier: f32,
        default_size: (f32, f32),
    ) -> io::Result<Option<(f32, f32)>>;
    fn BitmapForCurrentFrame(
        &self,
        image: &PaintImage,
        container: Option<DocumentImageBitmapRequest>,
    ) -> io::Result<ImmutableImageBitmap>;
}

mod content;
pub use content::{ImageResourceContentLease, ImageResourceContentUpdate, ImageResourceMetadata};

pub mod platform_resources;
