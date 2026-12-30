//! ImageBitmap's script face (Blink core/imagebitmap/image_bitmap.idl) and
//! createImageBitmap (modules/canvas/imagebitmap/image_bitmap_factories.cc,
//! ImageBitmapFactories::CreateImageBitmap and its per-source
//! CheckUsability / CreateImageBitmap, at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) over the canvas engine's
//! ImageBitmap (`canvas::image_bitmap`).
//!
//! createImageBitmap is the generated Window's host member (webapi_window's
//! image_bitmap_factories.idl: its arguments cross as `any`), which the
//! facade answers with [`CreateImageBitmap`]. The sources are the Window
//! store's ImageBitmap / OffscreenCanvas / ImageData objects, a Blob (its
//! bytes through [`crate::CanvasStore::BlobBytes`], decoded by
//! `image_decoders` as ImageBitmapLoader's decoder thread does), and the
//! Document's `<img>` and `<canvas>` elements. A Blob decodes in the call,
//! so the promise is settled when createImageBitmap returns (Blink resolves
//! it after the worker-pool decode). Not supported (InvalidStateError "The
//! image source is not usable."): HTMLVideoElement, SVGImageElement,
//! VideoFrame.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use canvas::canvas_pattern::{Canvas2DImage, Canvas2DImageAlpha};
use canvas::image_bitmap::{
    ColorSpaceConversionOption, ImageBitmap, ImageBitmapCropRect, ImageBitmapOptions,
    ImageOrientationOption, NormalizedCropRect, PremultiplyAlphaOption, ResizeQualityOption,
    SourceOrientation,
};
use dom::DOM;
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptHostRuntime,
};
use webapi_bindings::idl::{IDLException, IDLResult};

use crate::canvas_rendering_context_2d::{ImageDataObject, ObjectOf};
use crate::idl::ImageBitmapImpl;
use crate::offscreen_canvas::{OffscreenCanvasObject, RejectPromise, Resolved};
use crate::CanvasStore;

/// The interface this module binds.
pub const IMAGE_BITMAP_INTERFACE: &str = "ImageBitmap";

/// The Window store's ImageBitmap.
pub struct ImageBitmapObject(pub ImageBitmap);

impl ScriptNativeObject for ImageBitmapObject {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        IMAGE_BITMAP_INTERFACE
    }
}

/// The native side of the generated ImageBitmap.
pub struct ImageBitmapBinding(pub Rc<ImageBitmapObject>);

impl ImageBitmapImpl for ImageBitmapBinding {
    fn width(&self) -> IDLResult<u32> {
        Ok(self.0 .0.width())
    }
    fn height(&self) -> IDLResult<u32> {
        Ok(self.0 .0.height())
    }
    fn close(&mut self) -> IDLResult<()> {
        self.0 .0.close();
        Ok(())
    }
}

/// The ExceptionContext prefix of createImageBitmap's errors.
const PREFIX: &str = "Failed to execute 'createImageBitmap' on 'Window'";

/// ImageBitmapSourceError (image_bitmap_source.h) as ThrowExceptionForStatus
/// (image_bitmap_factories.cc:98-128) throws it.
fn SourceError(error: &str) -> IDLException {
    IDLException::DOM("InvalidStateError", error)
}
const ERROR_UNDECODABLE: &str = "The HTMLImageElement provided is in the 'broken' state.";
const ERROR_ZERO_WIDTH: &str = "The image source's width is 0.";
const ERROR_ZERO_HEIGHT: &str = "The image source's height is 0.";
const ERROR_NOT_USABLE: &str = "The image source is not usable.";
const ERROR_ALLOCATION: &str = "The ImageBitmap could not be allocated.";
const ERROR_UNDECODABLE_SOURCE: &str = "The source image could not be decoded.";

/// CheckUsability's zero-size outcome for a `width` x `height` source.
fn CheckSize(width: u32, height: u32) -> IDLResult<()> {
    if width == 0 {
        return Err(SourceError(ERROR_ZERO_WIDTH));
    }
    if height == 0 {
        return Err(SourceError(ERROR_ZERO_HEIGHT));
    }
    Ok(())
}

/// A usable ImageBitmapSource's frame.
enum BitmapSource {
    /// The source's current frame, in its stored orientation.
    Image(Canvas2DImage, SourceOrientation),
    /// A Blob's bytes, decoded after the checks.
    Blob(Arc<[u8]>),
    /// A source whose frame is transparent black of this size (a canvas
    /// without a context).
    Blank(u32, u32, bool),
    /// A source that yields no frame (the bitmap "could not be allocated").
    Nothing,
}

/// The ImageBitmapSource `value` (its object id already in the store's
/// namespace) with its CheckUsability (image_bitmap_factories.cc:262-266).
/// The TypeError of a value that is no ImageBitmapSource.
fn ResolveSource<S: CanvasStore + ?Sized>(
    store: &S,
    document: &RefCell<DOM>,
    value: &HostValue,
    runtime: &mut dyn JavaScriptHostRuntime,
) -> IDLResult<BitmapSource> {
    let not_a_source = || {
        IDLException::TypeError(format!(
            "{PREFIX}: The provided value is not of type '(Blob or HTMLCanvasElement or HTMLImageElement or HTMLVideoElement or ImageBitmap or ImageData or OffscreenCanvas or SVGImageElement or VideoFrame)'."
        ))
    };
    // A Blob (ImageBitmapFactories::CreateImageBitmapFromBlob).
    if let Some(bytes) = store.BlobBytes(value) {
        return Ok(BitmapSource::Blob(bytes?));
    }
    let HostValue::Object(HostObjectRef { id }) = value else {
        return Err(not_a_source());
    };
    let id = *id;
    // ImageBitmap::CheckUsability: a closed bitmap is kInvalid.
    if let Some(bitmap) = ObjectOf::<ImageBitmapObject, S>(store, id) {
        let Some(image) = bitmap.0.BitmapImage() else {
            return Err(SourceError(ERROR_NOT_USABLE));
        };
        return Ok(BitmapSource::Image(image, 1));
    }
    // OffscreenCanvas::CheckUsability / ImageBitmap(OffscreenCanvas*).
    if let Some(offscreen) = ObjectOf::<OffscreenCanvasObject, S>(store, id) {
        use canvas::offscreen_canvas::OffscreenCanvasSourceImage as Source;
        let canvas = &offscreen.canvas;
        if canvas.IsNeutered() {
            return Err(SourceError(ERROR_NOT_USABLE));
        }
        CheckSize(canvas.Width(), canvas.Height())?;
        return Ok(match canvas.GetSourceImageForCanvas() {
            Source::Image(image) => BitmapSource::Image(image, 1),
            Source::NoContext | Source::ZeroSize => BitmapSource::Nothing,
        });
    }
    // ImageData (image_bitmap.cc ImageBitmap(ImageData*)): its pixels,
    // unpremultiplied; a detached buffer is kInvalid.
    if let Some(data) = ObjectOf::<ImageDataObject, S>(store, id) {
        let Some(buffer) = data.Pixels(runtime) else {
            return Err(SourceError(ERROR_NOT_USABLE));
        };
        CheckSize(buffer.width, buffer.height)?;
        let image = Canvas2DImage::new(
            buffer.width,
            buffer.height,
            Arc::new(buffer.data.into()),
            Canvas2DImageAlpha::Unpremultiplied,
            true,
        );
        return Ok(image.map_or(BitmapSource::Nothing, |image| BitmapSource::Image(image, 1)));
    }
    // The Document's elements.
    enum Element {
        Canvas(Rc<RefCell<canvas::HTMLCanvasElementState>>),
        Image(Option<Rc<dom::persistent_document::HTMLImageLoader>>),
        Unsupported,
    }
    let element = {
        let owner = document.borrow();
        let document = owner.GetDocument();
        let Some(index) = document.FindNodeById(id) else {
            return Err(not_a_source());
        };
        let node = document.Node(index);
        if node.IsHTMLElement("canvas") {
            Element::Canvas(document.CanvasElementState(index))
        } else if node.IsHTMLElement("img") {
            Element::Image(document.ExistingHTMLImageLoader(index))
        } else if node.IsHTMLElement("video") {
            // HTMLVideoElement::CheckUsability / ImageBitmap(HTMLVideoElement*):
            // the player's current frame; none yet (readyState below
            // HAVE_CURRENT_DATA) is an InvalidStateError.
            let state = document.MediaElementState(index);
            let frame = state.current_video_frame.borrow().clone();
            let Some(frame) = frame else {
                return Err(SourceError(ERROR_NOT_USABLE));
            };
            CheckSize(frame.width, frame.height)?;
            let origin_clean = !state.video_would_taint_origin.get();
            let image = frame.ConvertToRGBA().and_then(|rgba| {
                Canvas2DImage::new(
                    frame.width,
                    frame.height,
                    Arc::new(rgba.into()),
                    Canvas2DImageAlpha::Unpremultiplied,
                    origin_clean,
                )
            });
            return Ok(image.map_or(BitmapSource::Nothing, |image| BitmapSource::Image(image, 1)));
        } else if node.IsElement("image", dom::persistent_document::DOMNamespace::kSVG) {
            Element::Unsupported
        } else {
            return Err(not_a_source());
        }
    };
    match element {
        // HTMLCanvasElement::CheckUsability, then ImageBitmap(canvas):
        // GetSourceImageForCanvas (a canvas without a context is
        // transparent black of its size).
        Element::Canvas(owner) => {
            let (width, height, origin_clean) = {
                let state = owner.borrow();
                (state.Width(), state.Height(), state.OriginClean())
            };
            let placeholder = owner.borrow().IsPlaceholder();
            if !placeholder {
                CheckSize(width, height)?;
            }
            let has_frame = placeholder || owner.borrow().ContextType().is_some();
            if !has_frame {
                return Ok(BitmapSource::Blank(width, height, origin_clean));
            }
            let image = owner.borrow_mut().SnapshotImage();
            Ok(image.map_or(BitmapSource::Nothing, |image| BitmapSource::Image(image, 1)))
        }
        // HTMLImageElement::CheckUsability (image_element_base.cc): a broken
        // image is kUndecodable, an incomplete one kIncomplete, a zero-sized
        // one kZeroWidth / kZeroHeight.
        Element::Image(loader) => {
            let Some(content) = loader.and_then(|loader| loader.GetContent()) else {
                return Err(SourceError(ERROR_NOT_USABLE));
            };
            if content.ErrorOccurred() {
                return Err(SourceError(ERROR_UNDECODABLE));
            }
            if !content.IsLoaded() || !content.HasImage() {
                return Err(SourceError(ERROR_NOT_USABLE));
            }
            // CanvasImageSource::WouldTaintOrigin.
            let origin_clean = !content.AccessCheckFailed()
                && content
                    .ImageSnapshot()
                    .is_some_and(|image| image.is_cors_same_origin);
            let Ok(bitmap) = content.BitmapForCurrentFrame(None) else {
                return Err(SourceError(ERROR_NOT_USABLE));
            };
            CheckSize(bitmap.width, bitmap.height)?;
            let image = Canvas2DImage::new(
                bitmap.width,
                bitmap.height,
                bitmap.rgba8,
                Canvas2DImageAlpha::Unpremultiplied,
                origin_clean,
            );
            Ok(image.map_or(BitmapSource::Nothing, |image| BitmapSource::Image(image, 1)))
        }
        Element::Unsupported => Err(SourceError(ERROR_NOT_USABLE)),
    }
}

/// A Blob's bytes decoded (DecodeImageOnDecoderThread: the decoder
/// selected by sniffing, frame 0, its orientation).
fn DecodeBlob(
    images: Option<&dyn image_decoders::ImageProvider>,
    bytes: Arc<[u8]>,
) -> Option<(Canvas2DImage, SourceOrientation)> {
    let decoded = image_decoders::decoder_admission::DecodeBlob(images?, &bytes)?;
    let alpha = match decoded.alpha_type {
        image_resource::PaintImageAlphaType::Premultiplied => Canvas2DImageAlpha::Premultiplied,
        image_resource::PaintImageAlphaType::Unpremultiplied => Canvas2DImageAlpha::Unpremultiplied,
    };
    let orientation = decoded.orientation as u8;
    let image = Canvas2DImage::new(
        decoded.width,
        decoded.height,
        Arc::new(decoded.rgba8.into()),
        alpha,
        // ResolvePromiseOnOriginalThread: image->SetOriginClean(true).
        true,
    )?;
    Some((image, orientation))
}

/// An ECMAScript value converted to an IDL enumeration member of
/// `values` (the generated enumeration conversion): the TypeError of
/// another string.
fn EnumMember(
    runtime: &mut dyn JavaScriptHostRuntime,
    value: &HostValue,
    values: &[&'static str],
    member: &str,
    type_name: &str,
) -> IDLResult<&'static str> {
    let text = Completed(runtime.ToString(value))?;
    let text = match &text {
        HostValue::String(text) => text.clone(),
        HostValue::String16(units) => String::from_utf16_lossy(units),
        _ => String::new(),
    };
    values
        .iter()
        .find(|candidate| **candidate == text)
        .copied()
        .ok_or_else(|| {
            IDLException::TypeError(format!(
                "{PREFIX}: Failed to read the '{member}' property from 'ImageBitmapOptions': The provided value '{text}' is not a valid enum value of type {type_name}."
            ))
        })
}

/// The value of a runtime call, or the exception it threw.
fn Completed(result: HostResult) -> IDLResult<HostValue> {
    webapi_bindings::idl::FromHostResult(result)
}

/// An [EnforceRange] unsigned long (Web IDL ConvertToInt with
/// EnforceRange): the TypeError of a non-finite or out-of-range number.
fn EnforceRangeUnsignedLong(runtime: &mut dyn JavaScriptHostRuntime, value: &HostValue, member: &str) -> IDLResult<u32> {
    let number = match Completed(runtime.ToNumber(value))? {
        HostValue::Number(number) => number,
        _ => f64::NAN,
    };
    let message = || {
        IDLException::TypeError(format!(
            "{PREFIX}: Failed to read the '{member}' property from 'ImageBitmapOptions': Value is outside the 'unsigned long' value range."
        ))
    };
    if !number.is_finite() {
        return Err(message());
    }
    let truncated = number.trunc();
    if !(0.0..=u32::MAX as f64).contains(&truncated) {
        return Err(message());
    }
    Ok(truncated as u32)
}

/// The ImageBitmapOptions dictionary (image_bitmap_options.idl) converted
/// from `value`: its members read in lexicographic order, each defaulted
/// when undefined. Undefined and null are the empty dictionary; another
/// non-object is a TypeError.
fn ConvertOptions(runtime: &mut dyn JavaScriptHostRuntime, value: Option<&HostValue>) -> IDLResult<ImageBitmapOptions> {
    let mut options = ImageBitmapOptions::default();
    let Some(value) = value else {
        return Ok(options);
    };
    if runtime.IsUndefined(value) || runtime.IsNull(value) {
        return Ok(options);
    }
    if !runtime.IsObject(value) {
        return Err(IDLException::TypeError(format!(
            "{PREFIX}: The provided value is not of type 'ImageBitmapOptions'."
        )));
    }
    let member = |runtime: &mut dyn JavaScriptHostRuntime, name: &str| -> IDLResult<Option<HostValue>> {
        let value = Completed(runtime.GetProperty(value, name))?;
        Ok((!runtime.IsUndefined(&value)).then_some(value))
    };
    if let Some(value) = member(runtime, "colorSpaceConversion")? {
        options.color_space_conversion =
            match EnumMember(runtime, &value, &["none", "default"], "colorSpaceConversion", "ColorSpaceConversion")? {
                "none" => ColorSpaceConversionOption::None,
                _ => ColorSpaceConversionOption::Default,
            };
    }
    if let Some(value) = member(runtime, "imageOrientation")? {
        options.image_orientation =
            match EnumMember(runtime, &value, &["from-image", "none", "flipY"], "imageOrientation", "ImageOrientation")? {
                "none" => ImageOrientationOption::None,
                "flipY" => ImageOrientationOption::FlipY,
                _ => ImageOrientationOption::FromImage,
            };
    }
    if let Some(value) = member(runtime, "premultiplyAlpha")? {
        options.premultiply_alpha =
            match EnumMember(runtime, &value, &["none", "premultiply", "default"], "premultiplyAlpha", "PremultiplyAlpha")? {
                "none" => PremultiplyAlphaOption::None,
                "premultiply" => PremultiplyAlphaOption::Premultiply,
                _ => PremultiplyAlphaOption::Default,
            };
    }
    if let Some(value) = member(runtime, "resizeHeight")? {
        options.resize_height = Some(EnforceRangeUnsignedLong(runtime, &value, "resizeHeight")?);
    }
    if let Some(value) = member(runtime, "resizeQuality")? {
        options.resize_quality = match EnumMember(
            runtime,
            &value,
            &["pixelated", "low", "medium", "high"],
            "resizeQuality",
            "ResizeQuality",
        )? {
            "pixelated" => ResizeQualityOption::Pixelated,
            "medium" => ResizeQualityOption::Medium,
            "high" => ResizeQualityOption::High,
            _ => ResizeQualityOption::Low,
        };
    }
    if let Some(value) = member(runtime, "resizeWidth")? {
        options.resize_width = Some(EnforceRangeUnsignedLong(runtime, &value, "resizeWidth")?);
    }
    Ok(options)
}

/// A `long` argument (Web IDL ToInt32 without [EnforceRange]).
fn Long(runtime: &mut dyn JavaScriptHostRuntime, value: &HostValue) -> IDLResult<i32> {
    match Completed(runtime.ToInt32(value))? {
        HostValue::Number(number) => Ok(number as i32),
        _ => Ok(0),
    }
}

/// The overload and its converted arguments: (source, crop rect, options).
fn ConvertArguments<'a>(
    runtime: &mut dyn JavaScriptHostRuntime,
    arguments: &'a [HostValue],
) -> IDLResult<(&'a HostValue, Option<ImageBitmapCropRect>, ImageBitmapOptions)> {
    // Web IDL overload resolution by argument count: the trailing
    // undefined slots of the `any` wire are not arguments.
    let count = arguments
        .iter()
        .rposition(|value| !matches!(value, HostValue::Undefined(_)))
        .map_or(0, |last| last + 1);
    match count {
        0 => Err(IDLException::TypeError(format!(
            "{PREFIX}: 1 argument required, but only 0 present."
        ))),
        1 | 2 => {
            let options = ConvertOptions(runtime, arguments.get(1))?;
            Ok((&arguments[0], None, options))
        }
        5 | 6 => {
            let sx = Long(runtime, &arguments[1])?;
            let sy = Long(runtime, &arguments[2])?;
            let sw = Long(runtime, &arguments[3])?;
            let sh = Long(runtime, &arguments[4])?;
            let options = ConvertOptions(runtime, arguments.get(5))?;
            // image_bitmap_factories.cc CreateImageBitmap(..., sx, sy, sw, sh):
            // NormalizedCropRect.
            Ok((&arguments[0], Some(NormalizedCropRect(sx, sy, sw, sh)), options))
        }
        count => Err(IDLException::TypeError(format!(
            "{PREFIX}: Valid arities are: [1, 2, 5, 6], but {count} arguments provided."
        ))),
    }
}

/// ImageBitmapFactories::CreateImageBitmap (image_bitmap_factories.cc
/// :180-272) with `arguments` the Window host member's (each object
/// argument already in the store's namespace): a promise for the new
/// ImageBitmap, rejected with any exception.
pub fn CreateImageBitmap<S: CanvasStore + ?Sized>(
    store: &S,
    document: &RefCell<DOM>,
    images: Option<&dyn crate::ImageProvider>,
    arguments: &[HostValue],
    runtime: &mut dyn JavaScriptHostRuntime,
) -> HostResult {
    let result = CreateImageBitmapPromise(store, document, images, arguments, runtime);
    let result = match result {
        Ok(promise) => Ok(promise),
        Err(error) => RejectPromise(store, runtime, PREFIX, error),
    };
    match result {
        Ok(promise) => webapi_bindings::host_result::value(promise),
        Err(error) => error.IntoHostResult(),
    }
}

fn CreateImageBitmapPromise<S: CanvasStore + ?Sized>(
    store: &S,
    document: &RefCell<DOM>,
    images: Option<&dyn crate::ImageProvider>,
    arguments: &[HostValue],
    runtime: &mut dyn JavaScriptHostRuntime,
) -> IDLResult<HostValue> {
    let (source, crop_rect, options) = ConvertArguments(runtime, arguments)?;
    let source = ResolveSource(store, document, source, runtime)?;
    // image_bitmap_factories.cc:250-260.
    if let Some(crop) = crop_rect {
        if crop.width == 0 || crop.height == 0 {
            return Err(IDLException::RangeError(format!(
                "The crop rect {} is 0.",
                if crop.width != 0 { "height" } else { "width" }
            )));
        }
    }
    if options.resize_width == Some(0) || options.resize_height == Some(0) {
        return Err(IDLException::DOM(
            "InvalidStateError",
            "The options's resizeWidth or resizeHeight is 0.",
        ));
    }
    let bitmap = match source {
        BitmapSource::Blob(bytes) => {
            // ImageBitmapLoader: decode, then ImageBitmap(image, crop, options).
            let Some((image, orientation)) = DecodeBlob(images, bytes) else {
                return Err(IDLException::DOM("InvalidStateError", ERROR_UNDECODABLE_SOURCE));
            };
            ImageBitmap::Create(&image, orientation, crop_rect, &options)
        }
        BitmapSource::Image(image, orientation) => {
            ImageBitmap::Create(&image, orientation, crop_rect, &options)
        }
        BitmapSource::Blank(width, height, origin_clean) => {
            ImageBitmap::CreateBlank((width, height), crop_rect, &options, origin_clean)
        }
        BitmapSource::Nothing => None,
    };
    // ImageBitmapSource::FulfillImageBitmap: a bitmap without an image is
    // "could not be allocated".
    let Some(bitmap) = bitmap else {
        return Err(IDLException::DOM("InvalidStateError", ERROR_ALLOCATION));
    };
    let object: Rc<dyn ScriptNativeObject> = Rc::new(ImageBitmapObject(bitmap));
    let id = store.EnsureObject(object);
    let value = store.NativeValue(id);
    Resolved(runtime, value)
}
