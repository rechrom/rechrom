//! CanvasRenderingContext2D's script face (Blink modules/canvas/canvas2d/
//! canvas_rendering_context_2d.idl with its BaseRenderingContext2D,
//! Canvas2DRecorderContext and CanvasPath mixins, canvas_gradient.idl,
//! canvas_pattern.idl, and core/html/canvas text_metrics.idl and
//! image_data.idl, at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) over the
//! canvas engine's CanvasRenderingContext2D (`canvas::canvas_2d`).
//!
//! The context, its gradients, patterns, TextMetrics and ImageData are
//! native objects of the Window's wrapper store (their ScriptWrappables).
//! [`GetContext2D`] answers getContext('2d') (HTMLCanvasElement::
//! GetCanvasRenderingContext with the 2d factory the Page injects); the
//! generated members on these wrappers are prepared by
//! [`PrepareCanvas2DMember`] and run, once every host and document borrow
//! is released, with the realm runtime (ImageData's Uint8ClampedArray) and
//! the Window's Document (the CanvasImageSource elements).
//!
//! A gradient or pattern wrapper's identity is its engine object's
//! (CanvasStyle keeps the same CanvasGradient / CanvasPattern, so
//! `ctx.fillStyle === gradient`); the context's identity is its canvas
//! element's context owner (getContext('2d') returns the same object).

use webapi_bindings::bootstrap::CanvasModules;
pub use webapi_bindings::bootstrap::CANVAS_2D_AVAILABLE as AVAILABLE;

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use canvas::canvas_2d::{Canvas2DContextFactory, CanvasRenderingContext2D};
use canvas::canvas_exception::CanvasException;
use canvas::canvas_gradient::CanvasGradient;
use canvas::canvas_pattern::{Canvas2DImage, Canvas2DImageAlpha, CanvasPattern};
use canvas::canvas_style::CanvasStyle;
use canvas::image_data::ImageDataBuffer;
use dom::{Document, DOM};
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{
    HostCall, HostContinuation, HostObjectRef, HostResult, HostValue, JavaScriptExceptionKind,
    JavaScriptHostRuntime, JavaScriptNull,
};
use webapi_bindings::idl::{
    DOMString, FromIDLValue, IDLContext, IDLException, IDLOperation, IDLResult,
};
use webapi_bindings::wrapper_store::GeneratedCall;

use crate::idl::{
    CanvasDirection, CanvasFillRule, CanvasGradientImpl, CanvasPatternImpl,
    CanvasRenderingContext2DImpl, CanvasRenderingContext2DSettings, CanvasTextAlign,
    CanvasTextBaseline, DOMMatrix2DInit, ImageDataImpl, ImageDataSettings, ImageSmoothingQuality,
    PredefinedColorSpace, TextMetricsImpl,
};
use crate::path_2d::{Path2DOf, Path2DStore};

pub const CONTEXT_2D_INTERFACE: &str = "CanvasRenderingContext2D";
pub const OFFSCREEN_CONTEXT_2D_INTERFACE: &str = "OffscreenCanvasRenderingContext2D";
pub const GRADIENT_INTERFACE: &str = "CanvasGradient";
pub const PATTERN_INTERFACE: &str = "CanvasPattern";
pub const TEXT_METRICS_INTERFACE: &str = "TextMetrics";
pub const IMAGE_DATA_INTERFACE: &str = "ImageData";
pub const OFFSCREEN_CANVAS_INTERFACE: &str = crate::offscreen_canvas::OFFSCREEN_CANVAS_INTERFACE;
pub const IMAGE_BITMAP_INTERFACE: &str = crate::image_bitmap::IMAGE_BITMAP_INTERFACE;
pub const BITMAP_RENDERER_INTERFACE: &str =
    crate::image_bitmap_rendering_context::BITMAP_RENDERER_INTERFACE;

/// The interfaces this module binds (with OffscreenCanvas, ImageBitmap and
/// ImageBitmapRenderingContext, whose members it routes to their modules).
pub const INTERFACES: &[&str] = if AVAILABLE {
    &[
        CONTEXT_2D_INTERFACE,
        OFFSCREEN_CONTEXT_2D_INTERFACE,
        GRADIENT_INTERFACE,
        PATTERN_INTERFACE,
        TEXT_METRICS_INTERFACE,
        IMAGE_DATA_INTERFACE,
        OFFSCREEN_CANVAS_INTERFACE,
        IMAGE_BITMAP_INTERFACE,
        BITMAP_RENDERER_INTERFACE,
    ]
} else {
    &[IMAGE_DATA_INTERFACE, OFFSCREEN_CANVAS_INTERFACE, IMAGE_BITMAP_INTERFACE, BITMAP_RENDERER_INTERFACE]
};

// ---------------------------------------------------------------------------
// Native objects.

/// The canvas a context object reaches back to (`canvas`).
pub enum ContextCanvas {
    /// The HTMLCanvasElement's wrapper id.
    Element(u64),
    /// The OffscreenCanvas's object (OffscreenCanvasRenderingContext2D::
    /// offscreenCanvasForBinding); the canvas object owns the context
    /// object, which keeps it weakly and traces it.
    Offscreen(std::rc::Weak<crate::offscreen_canvas::OffscreenCanvasObject>),
}

impl ContextCanvas {
    /// The canvas's wrapper id in `store` (an OffscreenCanvas's existing
    /// wrapper, or a new one when script dropped it).
    pub fn WrapperId<S: Path2DStore + ?Sized>(&self, store: &S) -> Option<u64> {
        match self {
            Self::Element(id) => Some(*id),
            Self::Offscreen(canvas) => {
                let canvas: Rc<dyn ScriptNativeObject> = canvas.upgrade()?;
                Some(store.EnsureObject(canvas))
            }
        }
    }
    /// The OffscreenCanvas object, for tracing.
    pub fn Visit(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Self::Offscreen(canvas) = self {
            if let Some(canvas) = canvas.upgrade() {
                let canvas: Rc<dyn ScriptNativeObject> = canvas;
                visit(canvas);
            }
        }
    }
}

/// The Window store's CanvasRenderingContext2D or
/// OffscreenCanvasRenderingContext2D: the engine context, its canvas and
/// its identity (a canvas element's context owner's address, or the
/// offscreen context's own state).
pub struct CanvasRenderingContext2DObject {
    pub context: CanvasRenderingContext2D,
    pub canvas: ContextCanvas,
    identity: usize,
    /// The canvas element's context owner, kept with the wrapper.
    _owner: Option<Rc<RefCell<canvas::HTMLCanvasElementState>>>,
}

impl CanvasRenderingContext2DObject {
    /// An OffscreenCanvas's 2D context object.
    pub fn Offscreen(
        context: CanvasRenderingContext2D,
        canvas: std::rc::Weak<crate::offscreen_canvas::OffscreenCanvasObject>,
    ) -> Self {
        Self {
            identity: context.ScriptIdentity(),
            context,
            canvas: ContextCanvas::Offscreen(canvas),
            _owner: None,
        }
    }
}

impl ScriptNativeObject for CanvasRenderingContext2DObject {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptIdentity(&self) -> usize {
        self.identity
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        match self.canvas {
            ContextCanvas::Element(_) => CONTEXT_2D_INTERFACE,
            ContextCanvas::Offscreen(_) => OFFSCREEN_CONTEXT_2D_INTERFACE,
        }
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        self.canvas.Visit(visit);
    }
}

/// The Window store's CanvasGradient; its identity is the engine gradient.
pub struct CanvasGradientObject(pub Rc<CanvasGradient>);

impl ScriptNativeObject for CanvasGradientObject {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptIdentity(&self) -> usize {
        Rc::as_ptr(&self.0) as *const () as usize
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        GRADIENT_INTERFACE
    }
}

/// The Window store's CanvasPattern; its identity is the engine pattern.
pub struct CanvasPatternObject(pub Rc<CanvasPattern>);

impl ScriptNativeObject for CanvasPatternObject {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptIdentity(&self) -> usize {
        Rc::as_ptr(&self.0) as *const () as usize
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        PATTERN_INTERFACE
    }
}

/// The Window store's TextMetrics (a new object per measureText call).
pub struct TextMetricsObject(pub canvas::text_metrics::TextMetrics);

impl ScriptNativeObject for TextMetricsObject {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        TEXT_METRICS_INTERFACE
    }
}

/// Where an ImageData's pixels live: the native bytes until script first
/// reads `data`, then the Uint8ClampedArray script holds (Blink's
/// ImageData keeps one DOMUint8ClampedArray, so `data` is the same object
/// on every read and script writes land in the pixels putImageData reads).
enum ImageDataStorage {
    Native(Vec<u8>),
    Script(HostValue),
}

/// The Window store's ImageData.
pub struct ImageDataObject {
    width: u32,
    height: u32,
    storage: RefCell<ImageDataStorage>,
}

impl ImageDataObject {
    fn new(buffer: ImageDataBuffer) -> Self {
        Self {
            width: buffer.width,
            height: buffer.height,
            storage: RefCell::new(ImageDataStorage::Native(buffer.data)),
        }
    }

    /// ImageData::data: the one Uint8ClampedArray, created on first read.
    fn Data(&self, runtime: &mut dyn JavaScriptHostRuntime) -> HostResult {
        let mut storage = self.storage.borrow_mut();
        let bytes = match &*storage {
            ImageDataStorage::Script(array) => {
                return HostResult {
                    value: array.clone(),
                    ..Default::default()
                }
            }
            ImageDataStorage::Native(bytes) => bytes.clone(),
        };
        let result = runtime.CreateTypedArray("Uint8ClampedArray", &bytes);
        if result.thrown.is_none() && result.exception.is_none() {
            *storage = ImageDataStorage::Script(result.value.clone());
        }
        result
    }

    /// An ImageData of `width` x `height` over `data` (V8ScriptValue-
    /// Deserializer::ReadDOMObject's kImageDataTag: ImageData::
    /// CreateForTest-style construction from the serialized pixels,
    /// v8_script_value_deserializer.cc). None when `data` does not hold
    /// width * height RGBA pixels.
    pub fn FromSerializedPixels(width: u32, height: u32, data: Vec<u8>) -> Option<Self> {
        let length = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        (data.len() == length).then(|| Self {
            width,
            height,
            storage: RefCell::new(ImageDataStorage::Native(data)),
        })
    }
    /// V8ScriptValueSerializer::WriteDOMObject's ImageData fields
    /// (v8_script_value_serializer.cc: width, height, the raw bytes):
    /// the pixels as script sees them, `read` reading the
    /// DOMUint8ClampedArray once script holds it (empty when it is
    /// detached, IsBufferBaseDetached).
    pub fn SerializedPixels(
        &self,
        read: &mut dyn FnMut(&HostValue) -> Option<Vec<u8>>,
    ) -> (u32, u32, Vec<u8>) {
        let data = match &*self.storage.borrow() {
            ImageDataStorage::Native(bytes) => bytes.clone(),
            ImageDataStorage::Script(array) => read(array).unwrap_or_default(),
        };
        (self.width, self.height, data)
    }

    /// The pixels as they are now (the array's bytes once script has it).
    pub(crate) fn Pixels(&self, runtime: &mut dyn JavaScriptHostRuntime) -> Option<ImageDataBuffer> {
        let data = match &*self.storage.borrow() {
            ImageDataStorage::Native(bytes) => bytes.clone(),
            ImageDataStorage::Script(array) => runtime.ReadTypedArray(array)?,
        };
        Some(ImageDataBuffer {
            width: self.width,
            height: self.height,
            data,
        })
    }
}

impl ScriptNativeObject for ImageDataObject {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        IMAGE_DATA_INTERFACE
    }
}

pub(crate) fn ObjectOf<T: 'static, S: Path2DStore + ?Sized>(store: &S, id: u64) -> Option<Rc<T>> {
    let object: Rc<dyn Any> = store.ScriptObject(id)?;
    object.downcast().ok()
}

pub(crate) fn Wrap<S: Path2DStore + ?Sized>(store: &S, object: Rc<dyn ScriptNativeObject>) -> HostObjectRef {
    HostObjectRef {
        id: store.EnsureObject(object),
    }
}

/// Whether wrapper `id` of `store` implements `interface` (the generated
/// brand checks); `None` for an interface this module does not bind.
pub fn Implements<S: Path2DStore + ?Sized>(store: &S, id: u64, interface: &str) -> Option<bool> {
    Some(match interface {
        CONTEXT_2D_INTERFACE | OFFSCREEN_CONTEXT_2D_INTERFACE if AVAILABLE => {
            ObjectOf::<CanvasRenderingContext2DObject, S>(store, id)
                .is_some_and(|object| object.ScriptInterfaceName() == interface)
        }
        OFFSCREEN_CANVAS_INTERFACE if CanvasModules::AVAILABLE.offscreen => {
            ObjectOf::<crate::offscreen_canvas::OffscreenCanvasObject, S>(store, id).is_some()
        }
        IMAGE_BITMAP_INTERFACE if CanvasModules::AVAILABLE.image_bitmap => {
            ObjectOf::<crate::image_bitmap::ImageBitmapObject, S>(store, id).is_some()
        }
        BITMAP_RENDERER_INTERFACE if CanvasModules::AVAILABLE.image_bitmap => ObjectOf::<
            crate::image_bitmap_rendering_context::ImageBitmapRenderingContextObject,
            S,
        >(store, id)
        .is_some(),
        GRADIENT_INTERFACE if AVAILABLE => ObjectOf::<CanvasGradientObject, S>(store, id).is_some(),
        PATTERN_INTERFACE if AVAILABLE => ObjectOf::<CanvasPatternObject, S>(store, id).is_some(),
        TEXT_METRICS_INTERFACE if AVAILABLE => ObjectOf::<TextMetricsObject, S>(store, id).is_some(),
        IMAGE_DATA_INTERFACE if CanvasModules::AVAILABLE.image_data => ObjectOf::<ImageDataObject, S>(store, id).is_some(),
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// getContext('2d').

/// HTMLCanvasElement::GetCanvasRenderingContext for "2d" on canvas node
/// `index` of `document` (wrapper id `canvas`): the canvas's 2D context
/// (the same wrapper on every call), null when it already has another
/// context family or no 2d factory exists, else a new context from the
/// Page's factory (`create`, given the canvas's DOM node id).
pub fn GetContext2D<S: Path2DStore + ?Sized>(
    store: &S,
    document: &Document,
    index: usize,
    canvas: u64,
    attributes: canvas::CanvasContextCreationAttributesCore,
    create: Option<&dyn Fn(u64) -> Option<Canvas2DContextFactory>>,
) -> HostResult {
    let null = || webapi_bindings::host_result::value(HostValue::Null(JavaScriptNull));
    let owner = document.CanvasElementState(index);
    let existing = owner.borrow().ContextType();
    let context = match existing {
        Some(canvas::CanvasContextType::Canvas2D) => owner.borrow().RenderingContext2D(),
        Some(_) => return null(),
        None => {
            let Some(create) = create else {
                return null();
            };
            let Some(mut factory) = create(document.Node(index).Id()) else {
                return null();
            };
            let created = owner
                .borrow_mut()
                .GetCanvasRenderingContext(&mut factory, "2d", attributes)
                .is_some();
            if !created {
                return null();
            }
            factory.TakeCreated()
        }
    };
    let Some(context) = context else {
        return null();
    };
    let object: Rc<dyn ScriptNativeObject> = Rc::new(CanvasRenderingContext2DObject {
        context,
        canvas: ContextCanvas::Element(canvas),
        identity: Rc::as_ptr(&owner) as *const () as usize,
        _owner: Some(owner),
    });
    webapi_bindings::host_result::value(HostValue::Object(Wrap(store, object)))
}

// ---------------------------------------------------------------------------
// Helpers.

/// The ExceptionState of a canvas operation.
pub(crate) fn Exception(exception: CanvasException) -> IDLException {
    match exception {
        CanvasException::IndexSizeError(message) => IDLException::DOM("IndexSizeError", message),
        CanvasException::SyntaxError(message) => IDLException::DOM("SyntaxError", message),
        CanvasException::InvalidStateError(message) => {
            IDLException::DOM("InvalidStateError", message)
        }
        CanvasException::SecurityError(message) => IDLException::DOM("SecurityError", message),
        CanvasException::NotSupportedError(message) => {
            IDLException::DOM("NotSupportedError", message)
        }
        CanvasException::RangeError(message) => IDLException::RangeError(message),
        CanvasException::TypeError(message) => IDLException::TypeError(message),
        CanvasException::UnknownError(message) => IDLException::DOM("UnknownError", message),
        CanvasException::NotReadableError(message) => {
            IDLException::DOM("NotReadableError", message)
        }
    }
}

fn Context(interface: &'static str, member: &'static str, type_name: &'static str) -> IDLContext {
    IDLContext {
        interface,
        member,
        operation: IDLOperation::Get,
        argument: 0,
        type_name,
    }
}

/// The generated enumeration value named `value` (an engine keyword).
fn EnumValue<E: FromIDLValue>(value: &str, type_name: &'static str) -> IDLResult<E> {
    E::FromIDLValue(
        &HostValue::String(value.into()),
        &Context(CONTEXT_2D_INTERFACE, "", type_name),
    )
}

/// The frame a CanvasImageSource argument yields now
/// (CanvasImageSource::GetSourceImageForCanvas).
enum SourceImage {
    Image(Canvas2DImage),
    /// The source has no frame to draw yet (an image still loading, a
    /// source kind Rechrom does not draw): nothing is drawn.
    NotReady,
}

/// Resolve a CanvasImageSource (`value`, its object id already in the
/// store's namespace) against the Window's Document. `pattern` asks for
/// createPattern's frame of a canvas without a context (a transparent
/// frame of its size, as Blink's blank canvas snapshot).
fn ResolveImageSource<S: Path2DStore + ?Sized>(
    store: &S,
    document: &RefCell<DOM>,
    value: &HostValue,
    pattern: bool,
) -> IDLResult<SourceImage> {
    let HostValue::Object(HostObjectRef { id }) = value else {
        return Ok(SourceImage::NotReady);
    };
    // ImageBitmap::GetSourceImageForCanvas: its frame; a closed bitmap is
    // an InvalidStateError (CanvasImageSource::IsNeutered, checked by
    // BaseRenderingContext2D::drawImage / createPattern).
    if let Some(bitmap) = ObjectOf::<crate::image_bitmap::ImageBitmapObject, S>(store, *id) {
        return match bitmap.0.BitmapImage() {
            Some(image) => Ok(SourceImage::Image(image)),
            None => Err(IDLException::DOM(
                "InvalidStateError",
                "The image source is detached",
            )),
        };
    }
    // OffscreenCanvas::GetSourceImageForCanvas.
    if let Some(offscreen) = ObjectOf::<crate::offscreen_canvas::OffscreenCanvasObject, S>(store, *id) {
        use canvas::offscreen_canvas::OffscreenCanvasSourceImage as Source;
        let source = &offscreen.canvas;
        if source.IsNeutered() {
            return Err(IDLException::DOM("InvalidStateError", "The image source is detached"));
        }
        if source.Width() == 0 || source.Height() == 0 {
            return Err(IDLException::DOM(
                "InvalidStateError",
                "The image argument is an OffscreenCanvas element with a width or height of 0.",
            ));
        }
        return Ok(match source.GetSourceImageForCanvas() {
            Source::Image(image) => SourceImage::Image(image),
            Source::NoContext if pattern => canvas::image_bitmap::MakeBlankImage(source.Width(), source.Height())
                .map_or(SourceImage::NotReady, SourceImage::Image),
            Source::NoContext | Source::ZeroSize => SourceImage::NotReady,
        });
    }
    let (canvas_owner, image_loader) = {
        let owner = document.borrow();
        let document = owner.GetDocument();
        let Some(index) = document.FindNodeById(*id) else {
            return Ok(SourceImage::NotReady);
        };
        let node = document.Node(index);
        if node.IsHTMLElement("canvas") {
            (Some(document.CanvasElementState(index)), None)
        } else if node.IsHTMLElement("img") {
            (None, document.ExistingHTMLImageLoader(index))
        } else if node.IsHTMLElement("video") {
            // HTMLVideoElement::GetSourceImageForCanvas: the player's
            // current frame (none before HAVE_CURRENT_DATA: nothing is
            // drawn), tainting the canvas when the player would taint
            // (CanvasImageSource::WouldTaintOrigin).
            let state = document.MediaElementState(index);
            let frame = state.current_video_frame.borrow().clone();
            let Some(frame) = frame else {
                return Ok(SourceImage::NotReady);
            };
            let origin_clean = !state.video_would_taint_origin.get();
            let Some(rgba) = frame.ConvertToRGBA() else {
                return Ok(SourceImage::NotReady);
            };
            return Ok(Canvas2DImage::new(
                frame.width,
                frame.height,
                std::sync::Arc::new(rgba.into()),
                Canvas2DImageAlpha::Unpremultiplied,
                origin_clean,
            )
            .map_or(SourceImage::NotReady, SourceImage::Image));
        } else {
            return Ok(SourceImage::NotReady);
        }
    };
    if let Some(owner) = canvas_owner {
        // HTMLCanvasElement::GetSourceImageForCanvas: a zero-sized canvas
        // is an InvalidStateError (BaseRenderingContext2D::drawImage,
        // CanvasRenderingContext2D::createPattern).
        let (width, height) = {
            let state = owner.borrow();
            (state.Width(), state.Height())
        };
        if width == 0 || height == 0 {
            return Err(IDLException::DOM(
                "InvalidStateError",
                "The image argument is a canvas element with a width or height of 0.",
            ));
        }
        let snapshot = owner.borrow_mut().SnapshotImage();
        return Ok(match snapshot {
            Some(image) => SourceImage::Image(image),
            None if pattern => {
                let pixels = std::sync::Arc::new(vec![0u8; width as usize * height as usize * 4].into());
                Canvas2DImage::new(width, height, pixels, Canvas2DImageAlpha::Premultiplied, true)
                    .map_or(SourceImage::NotReady, SourceImage::Image)
            }
            None => SourceImage::NotReady,
        });
    }
    let Some(content) = image_loader.and_then(|loader| loader.GetContent()) else {
        return Ok(SourceImage::NotReady);
    };
    if content.ErrorOccurred() {
        return Err(IDLException::DOM(
            "InvalidStateError",
            "The HTMLImageElement provided is in the 'broken' state.",
        ));
    }
    if !content.IsLoaded() || !content.HasImage() {
        return Ok(SourceImage::NotReady);
    }
    // CanvasImageSource::WouldTaintOrigin: a no-CORS cross-origin response
    // or a failed access check taints the canvas.
    let origin_clean = !content.AccessCheckFailed()
        && content
            .ImageSnapshot()
            .is_some_and(|image| image.is_cors_same_origin);
    let Ok(bitmap) = content.BitmapForCurrentFrame(None) else {
        return Ok(SourceImage::NotReady);
    };
    Ok(
        Canvas2DImage::new(
            bitmap.width,
            bitmap.height,
            bitmap.rgba8,
            Canvas2DImageAlpha::Unpremultiplied,
            origin_clean,
        )
        .map_or(SourceImage::NotReady, SourceImage::Image),
    )
}

// ---------------------------------------------------------------------------
// The generated interfaces' native sides.

/// The native side of the generated CanvasRenderingContext2D for one
/// receiver.
pub struct Canvas2DBinding<'a, S: Path2DStore + ?Sized> {
    store: &'a S,
    object: Rc<CanvasRenderingContext2DObject>,
    document: &'a RefCell<DOM>,
    runtime: &'a mut dyn JavaScriptHostRuntime,
}

impl<S: Path2DStore + ?Sized> Canvas2DBinding<'_, S> {
    fn ctx(&self) -> &CanvasRenderingContext2D {
        &self.object.context
    }

    /// The engine path of a Path2D argument.
    fn Path(&self, path: &HostObjectRef, member: &'static str) -> IDLResult<canvas::path_builder::Path> {
        let path = Path2DOf(self.store, path.id).ok_or_else(|| {
            IDLException::TypeError(format!(
                "Failed to execute '{member}' on 'CanvasRenderingContext2D': parameter 1 is not of type 'Path2D'."
            ))
        })?;
        let path = path.0.borrow().GetPath();
        Ok(path)
    }

    fn WithPath<R>(&self, operation: impl FnOnce(&mut canvas::canvas_path::CanvasPath) -> R) -> R {
        self.ctx().WithPath(operation)
    }

    /// fillStyle / strokeStyle's getter value.
    fn StyleValue(&self, style: CanvasStyle) -> HostValue {
        match style {
            CanvasStyle::Color(color) => HostValue::String(color.SerializeAsCanvasColor()),
            CanvasStyle::Gradient(gradient) => {
                HostValue::Object(Wrap(self.store, Rc::new(CanvasGradientObject(gradient))))
            }
            CanvasStyle::Pattern(pattern) => {
                HostValue::Object(Wrap(self.store, Rc::new(CanvasPatternObject(pattern))))
            }
        }
    }

    /// fillStyle / strokeStyle's setter: a string colour, a CanvasGradient
    /// or a CanvasPattern; anything else is ignored
    /// (BaseRenderingContext2D::setFillStyle's V8 value dispatch).
    fn SetStyle(&self, value: &HostValue, fill: bool) -> IDLResult<()> {
        let ctx = self.ctx();
        match value {
            HostValue::String(text) => {
                if fill {
                    ctx.setFillStyleString(text)
                } else {
                    ctx.setStrokeStyleString(text)
                }
            }
            HostValue::String16(units) => {
                let text = String::from_utf16_lossy(units);
                if fill {
                    ctx.setFillStyleString(&text)
                } else {
                    ctx.setStrokeStyleString(&text)
                }
            }
            HostValue::Object(HostObjectRef { id }) => {
                let style = if let Some(gradient) = ObjectOf::<CanvasGradientObject, S>(self.store, *id) {
                    CanvasStyle::Gradient(gradient.0.clone())
                } else if let Some(pattern) = ObjectOf::<CanvasPatternObject, S>(self.store, *id) {
                    CanvasStyle::Pattern(pattern.0.clone())
                } else {
                    return Ok(());
                };
                if fill {
                    ctx.setFillStyle(style)
                } else {
                    ctx.setStrokeStyle(style)
                }
            }
            // Numbers, booleans and other objects convert to a string in
            // Blink (ToString of the value); a non-colour string is
            // ignored, and so are they.
            _ => {}
        }
        Ok(())
    }

    fn ImageDataResult(&self, buffer: ImageDataBuffer) -> HostObjectRef {
        Wrap(self.store, Rc::new(ImageDataObject::new(buffer)))
    }

    fn ImageDataArgument(&mut self, imagedata: &HostObjectRef, member: &'static str) -> IDLResult<ImageDataBuffer> {
        let object = ObjectOf::<ImageDataObject, S>(self.store, imagedata.id).ok_or_else(|| {
            IDLException::TypeError(format!(
                "Failed to execute '{member}' on 'CanvasRenderingContext2D': parameter 1 is not of type 'ImageData'."
            ))
        })?;
        object.Pixels(self.runtime).ok_or_else(|| {
            IDLException::DOM("InvalidStateError", "The source data has been detached.")
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn DrawImage(
        &self,
        image: &HostValue,
        source: Option<[f64; 4]>,
        destination: [f64; 2],
        size: Option<[f64; 2]>,
    ) -> IDLResult<()> {
        let SourceImage::Image(image) = ResolveImageSource(self.store, self.document, image, false)? else {
            return Ok(());
        };
        let (width, height) = (f64::from(image.width), f64::from(image.height));
        let [sx, sy, sw, sh] = source.unwrap_or([0.0, 0.0, width, height]);
        let [dw, dh] = size.unwrap_or(match source {
            Some(_) => [sw, sh],
            None => [width, height],
        });
        self.ctx()
            .drawImage(&image, sx, sy, sw, sh, destination[0], destination[1], dw, dh);
        Ok(())
    }
}

impl<S: Path2DStore + ?Sized> CanvasRenderingContext2DImpl for Canvas2DBinding<'_, S> {
    /// CanvasRenderingContext2D::canvas, or OffscreenCanvasRenderingContext2D::
    /// offscreenCanvasForBinding (both bind through this member).
    fn canvas(&self) -> IDLResult<HostObjectRef> {
        let id = self
            .object
            .canvas
            .WrapperId(self.store)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))?;
        Ok(HostObjectRef { id })
    }
    fn getContextAttributes(&mut self) -> IDLResult<CanvasRenderingContext2DSettings> {
        let attributes = self.ctx().CreationAttributes();
        Ok(CanvasRenderingContext2DSettings {
            alpha: attributes.alpha,
            desynchronized: attributes.desynchronized,
            colorSpace: PredefinedColorSpace::Srgb,
            willReadFrequently: false,
        })
    }
    fn isContextLost(&mut self) -> IDLResult<bool> {
        Ok(self.ctx().IsContextLost())
    }

    // BaseRenderingContext2D: text.
    fn fillText(&mut self, text: DOMString, x: f64, y: f64, max_width: Option<f64>) -> IDLResult<()> {
        self.ctx().fillText(&text.ToText(), x, y, max_width);
        Ok(())
    }
    fn strokeText(&mut self, text: DOMString, x: f64, y: f64, max_width: Option<f64>) -> IDLResult<()> {
        self.ctx().strokeText(&text.ToText(), x, y, max_width);
        Ok(())
    }
    fn measureText(&mut self, text: DOMString) -> IDLResult<HostObjectRef> {
        let metrics = self.ctx().measureText(&text.ToText());
        Ok(Wrap(self.store, Rc::new(TextMetricsObject(metrics))))
    }

    // BaseRenderingContext2D: pixel manipulation.
    fn createImageData(&mut self, imagedata: HostObjectRef) -> IDLResult<HostObjectRef> {
        let object = ObjectOf::<ImageDataObject, S>(self.store, imagedata.id).ok_or_else(|| {
            IDLException::TypeError(
                "Failed to execute 'createImageData' on 'CanvasRenderingContext2D': parameter 1 is not of type 'ImageData'."
                    .into(),
            )
        })?;
        let buffer = ImageDataBuffer::Create(object.width, object.height).map_err(Exception)?;
        Ok(self.ImageDataResult(buffer))
    }
    fn createImageData_1(&mut self, sw: i32, sh: i32) -> IDLResult<HostObjectRef> {
        let buffer = self.ctx().createImageData(sw, sh).map_err(Exception)?;
        Ok(self.ImageDataResult(buffer))
    }
    fn createImageData_2(&mut self, sw: i32, sh: i32, _settings: ImageDataSettings) -> IDLResult<HostObjectRef> {
        self.createImageData_1(sw, sh)
    }
    fn getImageData(&mut self, sx: i32, sy: i32, sw: i32, sh: i32) -> IDLResult<HostObjectRef> {
        let buffer = self.ctx().getImageData(sx, sy, sw, sh).map_err(Exception)?;
        Ok(self.ImageDataResult(buffer))
    }
    fn getImageData_1(
        &mut self,
        sx: i32,
        sy: i32,
        sw: i32,
        sh: i32,
        _settings: ImageDataSettings,
    ) -> IDLResult<HostObjectRef> {
        self.getImageData(sx, sy, sw, sh)
    }
    fn putImageData(&mut self, imagedata: HostObjectRef, dx: i32, dy: i32) -> IDLResult<()> {
        let data = self.ImageDataArgument(&imagedata, "putImageData")?;
        self.ctx().putImageData(&data, dx, dy, None).map_err(Exception)
    }
    #[allow(clippy::too_many_arguments)]
    fn putImageData_1(
        &mut self,
        imagedata: HostObjectRef,
        dx: i32,
        dy: i32,
        dirty_x: i32,
        dirty_y: i32,
        dirty_width: i32,
        dirty_height: i32,
    ) -> IDLResult<()> {
        let data = self.ImageDataArgument(&imagedata, "putImageData")?;
        self.ctx()
            .putImageData(&data, dx, dy, Some([dirty_x, dirty_y, dirty_width, dirty_height]))
            .map_err(Exception)
    }

    // BaseRenderingContext2D: text drawing styles.
    fn font(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.ctx().font()))
    }
    fn setFont(&mut self, value: DOMString) -> IDLResult<()> {
        self.ctx().setFont(&value.ToText());
        Ok(())
    }
    fn textAlign(&self) -> IDLResult<CanvasTextAlign> {
        EnumValue(self.ctx().textAlign(), "CanvasTextAlign")
    }
    fn setTextAlign(&mut self, value: CanvasTextAlign) -> IDLResult<()> {
        self.ctx().setTextAlign(value.AsStr());
        Ok(())
    }
    fn textBaseline(&self) -> IDLResult<CanvasTextBaseline> {
        EnumValue(self.ctx().textBaseline(), "CanvasTextBaseline")
    }
    fn setTextBaseline(&mut self, value: CanvasTextBaseline) -> IDLResult<()> {
        self.ctx().setTextBaseline(value.AsStr());
        Ok(())
    }
    fn direction(&self) -> IDLResult<CanvasDirection> {
        EnumValue(self.ctx().direction(), "CanvasDirection")
    }
    fn setDirection(&mut self, value: CanvasDirection) -> IDLResult<()> {
        self.ctx().setDirection(value.AsStr());
        Ok(())
    }

    // Canvas2DRecorderContext: state.
    fn save(&mut self) -> IDLResult<()> {
        self.ctx().save();
        Ok(())
    }
    fn restore(&mut self) -> IDLResult<()> {
        self.ctx().restore();
        Ok(())
    }
    fn reset(&mut self) -> IDLResult<()> {
        self.ctx().reset();
        Ok(())
    }

    // Transformations.
    fn scale(&mut self, x: f64, y: f64) -> IDLResult<()> {
        self.ctx().scale(x, y);
        Ok(())
    }
    fn rotate(&mut self, angle: f64) -> IDLResult<()> {
        self.ctx().rotate(angle);
        Ok(())
    }
    fn translate(&mut self, x: f64, y: f64) -> IDLResult<()> {
        self.ctx().translate(x, y);
        Ok(())
    }
    fn transform(&mut self, a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) -> IDLResult<()> {
        self.ctx().transform(a, b, c, d, e, f);
        Ok(())
    }
    /// getTransform: a plain object with DOMMatrix's 2D members (Rechrom
    /// has no DOMMatrix interface yet; see the idl header).
    fn getTransform(&mut self) -> IDLResult<HostValue> {
        let [a, b, c, d, e, f] = self.ctx().getTransform();
        let number = |name: &str, value: f64| (name.to_owned(), HostValue::Number(value));
        let identity = [a, b, c, d, e, f] == [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        Ok(HostValue::Record(vec![
            number("a", a),
            number("b", b),
            number("c", c),
            number("d", d),
            number("e", e),
            number("f", f),
            number("m11", a),
            number("m12", b),
            number("m13", 0.0),
            number("m14", 0.0),
            number("m21", c),
            number("m22", d),
            number("m23", 0.0),
            number("m24", 0.0),
            number("m31", 0.0),
            number("m32", 0.0),
            number("m33", 1.0),
            number("m34", 0.0),
            number("m41", e),
            number("m42", f),
            number("m43", 0.0),
            number("m44", 1.0),
            ("is2D".to_owned(), HostValue::Boolean(true)),
            ("isIdentity".to_owned(), HostValue::Boolean(identity)),
        ]))
    }
    fn setTransform(&mut self, a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) -> IDLResult<()> {
        self.ctx().setTransform(a, b, c, d, e, f);
        Ok(())
    }
    /// setTransform(DOMMatrix2DInit): DOMMatrixReadOnly::fromMatrix2D, then
    /// the six components.
    fn setTransform_1(&mut self, transform: DOMMatrix2DInit) -> IDLResult<()> {
        let [a, b, c, d, e, f] = crate::path_2d::FromMatrix2D(&transform)?;
        self.ctx().setTransform(a, b, c, d, e, f);
        Ok(())
    }
    fn resetTransform(&mut self) -> IDLResult<()> {
        self.ctx().resetTransform();
        Ok(())
    }

    // Compositing and image smoothing.
    fn globalAlpha(&self) -> IDLResult<f64> {
        Ok(self.ctx().globalAlpha())
    }
    fn setGlobalAlpha(&mut self, value: f64) -> IDLResult<()> {
        self.ctx().setGlobalAlpha(value);
        Ok(())
    }
    fn globalCompositeOperation(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.ctx().globalCompositeOperation()))
    }
    fn setGlobalCompositeOperation(&mut self, value: DOMString) -> IDLResult<()> {
        self.ctx().setGlobalCompositeOperation(&value.ToText());
        Ok(())
    }
    fn filter(&self) -> IDLResult<HostValue> {
        Ok(HostValue::String(self.ctx().filter()))
    }
    fn setFilter(&mut self, value: HostValue) -> IDLResult<()> {
        match &value {
            HostValue::String(text) => self.ctx().setFilter(text),
            HostValue::String16(units) => self.ctx().setFilter(&String::from_utf16_lossy(units)),
            _ => {}
        }
        Ok(())
    }
    fn imageSmoothingEnabled(&self) -> IDLResult<bool> {
        Ok(self.ctx().imageSmoothingEnabled())
    }
    fn setImageSmoothingEnabled(&mut self, value: bool) -> IDLResult<()> {
        self.ctx().setImageSmoothingEnabled(value);
        Ok(())
    }
    fn imageSmoothingQuality(&self) -> IDLResult<ImageSmoothingQuality> {
        EnumValue(self.ctx().imageSmoothingQuality(), "ImageSmoothingQuality")
    }
    fn setImageSmoothingQuality(&mut self, value: ImageSmoothingQuality) -> IDLResult<()> {
        self.ctx().setImageSmoothingQuality(value.AsStr());
        Ok(())
    }

    // Colours and styles.
    fn strokeStyle(&self) -> IDLResult<HostValue> {
        Ok(self.StyleValue(self.ctx().strokeStyle()))
    }
    fn setStrokeStyle(&mut self, value: HostValue) -> IDLResult<()> {
        self.SetStyle(&value, false)
    }
    fn fillStyle(&self) -> IDLResult<HostValue> {
        Ok(self.StyleValue(self.ctx().fillStyle()))
    }
    fn setFillStyle(&mut self, value: HostValue) -> IDLResult<()> {
        self.SetStyle(&value, true)
    }
    fn createLinearGradient(&mut self, x0: f64, y0: f64, x1: f64, y1: f64) -> IDLResult<HostObjectRef> {
        let gradient = self.ctx().createLinearGradient(x0, y0, x1, y1);
        Ok(Wrap(self.store, Rc::new(CanvasGradientObject(gradient))))
    }
    fn createRadialGradient(
        &mut self,
        x0: f64,
        y0: f64,
        r0: f64,
        x1: f64,
        y1: f64,
        r1: f64,
    ) -> IDLResult<HostObjectRef> {
        let gradient = self
            .ctx()
            .createRadialGradient(x0, y0, r0, x1, y1, r1)
            .map_err(Exception)?;
        Ok(Wrap(self.store, Rc::new(CanvasGradientObject(gradient))))
    }
    fn createPattern(&mut self, image: HostValue, repetition_type: DOMString) -> IDLResult<Option<HostObjectRef>> {
        let SourceImage::Image(image) = ResolveImageSource(self.store, self.document, &image, true)? else {
            return Ok(None);
        };
        let repetition = repetition_type.ToText();
        let pattern = self
            .ctx()
            .createPattern(image, Some(repetition.as_str()))
            .map_err(Exception)?;
        Ok(Some(Wrap(self.store, Rc::new(CanvasPatternObject(pattern)))))
    }
    fn createConicGradient(&mut self, start_angle: f64, cx: f64, cy: f64) -> IDLResult<HostObjectRef> {
        let gradient = self.ctx().createConicGradient(start_angle, cx, cy);
        Ok(Wrap(self.store, Rc::new(CanvasGradientObject(gradient))))
    }

    // Shadows.
    fn shadowOffsetX(&self) -> IDLResult<f64> {
        Ok(self.ctx().shadowOffsetX())
    }
    fn setShadowOffsetX(&mut self, value: f64) -> IDLResult<()> {
        self.ctx().setShadowOffsetX(value);
        Ok(())
    }
    fn shadowOffsetY(&self) -> IDLResult<f64> {
        Ok(self.ctx().shadowOffsetY())
    }
    fn setShadowOffsetY(&mut self, value: f64) -> IDLResult<()> {
        self.ctx().setShadowOffsetY(value);
        Ok(())
    }
    fn shadowBlur(&self) -> IDLResult<f64> {
        Ok(self.ctx().shadowBlur())
    }
    fn setShadowBlur(&mut self, value: f64) -> IDLResult<()> {
        self.ctx().setShadowBlur(value);
        Ok(())
    }
    fn shadowColor(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.ctx().shadowColor()))
    }
    fn setShadowColor(&mut self, value: DOMString) -> IDLResult<()> {
        self.ctx().setShadowColor(&value.ToText());
        Ok(())
    }

    // Rects.
    fn clearRect(&mut self, x: f64, y: f64, width: f64, height: f64) -> IDLResult<()> {
        self.ctx().clearRect(x, y, width, height);
        Ok(())
    }
    fn fillRect(&mut self, x: f64, y: f64, width: f64, height: f64) -> IDLResult<()> {
        self.ctx().fillRect(x, y, width, height);
        Ok(())
    }
    fn strokeRect(&mut self, x: f64, y: f64, width: f64, height: f64) -> IDLResult<()> {
        self.ctx().strokeRect(x, y, width, height);
        Ok(())
    }

    // Path API.
    fn beginPath(&mut self) -> IDLResult<()> {
        self.ctx().beginPath();
        Ok(())
    }
    fn fill(&mut self, winding: Option<CanvasFillRule>) -> IDLResult<()> {
        self.ctx().fill(winding.map_or("nonzero", |rule| rule.AsStr()));
        Ok(())
    }
    fn fill_1(&mut self, path: HostObjectRef, winding: Option<CanvasFillRule>) -> IDLResult<()> {
        let path = self.Path(&path, "fill")?;
        self.ctx().fillPath(&path, winding.map_or("nonzero", |rule| rule.AsStr()));
        Ok(())
    }
    fn stroke(&mut self) -> IDLResult<()> {
        self.ctx().stroke();
        Ok(())
    }
    fn stroke_1(&mut self, path: HostObjectRef) -> IDLResult<()> {
        let path = self.Path(&path, "stroke")?;
        self.ctx().strokePath(&path);
        Ok(())
    }
    fn clip(&mut self, winding: Option<CanvasFillRule>) -> IDLResult<()> {
        self.ctx().clip(winding.map_or("nonzero", |rule| rule.AsStr()));
        Ok(())
    }
    fn clip_1(&mut self, path: HostObjectRef, winding: Option<CanvasFillRule>) -> IDLResult<()> {
        let path = self.Path(&path, "clip")?;
        self.ctx().clipPath(&path, winding.map_or("nonzero", |rule| rule.AsStr()));
        Ok(())
    }
    fn isPointInPath(&mut self, x: f64, y: f64, winding: Option<CanvasFillRule>) -> IDLResult<bool> {
        Ok(self
            .ctx()
            .isPointInPath(x, y, winding.map_or("nonzero", |rule| rule.AsStr())))
    }
    fn isPointInPath_1(
        &mut self,
        path: HostObjectRef,
        x: f64,
        y: f64,
        winding: Option<CanvasFillRule>,
    ) -> IDLResult<bool> {
        let path = self.Path(&path, "isPointInPath")?;
        Ok(self
            .ctx()
            .isPointInPathWithPath(&path, x, y, winding.map_or("nonzero", |rule| rule.AsStr())))
    }
    fn isPointInStroke(&mut self, x: f64, y: f64) -> IDLResult<bool> {
        Ok(self.ctx().isPointInStroke(x, y))
    }
    fn isPointInStroke_1(&mut self, path: HostObjectRef, x: f64, y: f64) -> IDLResult<bool> {
        let path = self.Path(&path, "isPointInStroke")?;
        Ok(self.ctx().isPointInStrokeWithPath(&path, x, y))
    }

    // Drawing images.
    fn drawImage(&mut self, image: HostValue, x: f64, y: f64) -> IDLResult<()> {
        self.DrawImage(&image, None, [x, y], None)
    }
    fn drawImage_1(&mut self, image: HostValue, x: f64, y: f64, width: f64, height: f64) -> IDLResult<()> {
        self.DrawImage(&image, None, [x, y], Some([width, height]))
    }
    #[allow(clippy::too_many_arguments)]
    fn drawImage_2(
        &mut self,
        image: HostValue,
        sx: f64,
        sy: f64,
        sw: f64,
        sh: f64,
        dx: f64,
        dy: f64,
        dw: f64,
        dh: f64,
    ) -> IDLResult<()> {
        self.DrawImage(&image, Some([sx, sy, sw, sh]), [dx, dy], Some([dw, dh]))
    }

    // Line styles.
    fn lineWidth(&self) -> IDLResult<f64> {
        Ok(self.ctx().lineWidth())
    }
    fn setLineWidth(&mut self, value: f64) -> IDLResult<()> {
        self.ctx().setLineWidth(value);
        Ok(())
    }
    fn lineCap(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.ctx().lineCap().into()))
    }
    fn setLineCap(&mut self, value: DOMString) -> IDLResult<()> {
        self.ctx().setLineCap(&value.ToText());
        Ok(())
    }
    fn lineJoin(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.ctx().lineJoin().into()))
    }
    fn setLineJoin(&mut self, value: DOMString) -> IDLResult<()> {
        self.ctx().setLineJoin(&value.ToText());
        Ok(())
    }
    fn miterLimit(&self) -> IDLResult<f64> {
        Ok(self.ctx().miterLimit())
    }
    fn setMiterLimit(&mut self, value: f64) -> IDLResult<()> {
        self.ctx().setMiterLimit(value);
        Ok(())
    }
    fn setLineDash(&mut self, dash: Vec<f64>) -> IDLResult<()> {
        self.ctx().setLineDash(&dash);
        Ok(())
    }
    fn getLineDash(&mut self) -> IDLResult<Vec<f64>> {
        Ok(self.ctx().getLineDash())
    }
    fn lineDashOffset(&self) -> IDLResult<f64> {
        Ok(self.ctx().lineDashOffset())
    }
    fn setLineDashOffset(&mut self, value: f64) -> IDLResult<()> {
        self.ctx().setLineDashOffset(value);
        Ok(())
    }

    // CanvasPath on the current default path.
    fn closePath(&mut self) -> IDLResult<()> {
        self.WithPath(|path| path.closePath());
        Ok(())
    }
    fn moveTo(&mut self, x: f64, y: f64) -> IDLResult<()> {
        self.WithPath(|path| path.moveTo(x, y));
        Ok(())
    }
    fn lineTo(&mut self, x: f64, y: f64) -> IDLResult<()> {
        self.WithPath(|path| path.lineTo(x, y));
        Ok(())
    }
    fn quadraticCurveTo(&mut self, cpx: f64, cpy: f64, x: f64, y: f64) -> IDLResult<()> {
        self.WithPath(|path| path.quadraticCurveTo(cpx, cpy, x, y));
        Ok(())
    }
    fn bezierCurveTo(
        &mut self,
        cp1x: f64,
        cp1y: f64,
        cp2x: f64,
        cp2y: f64,
        x: f64,
        y: f64,
    ) -> IDLResult<()> {
        self.WithPath(|path| path.bezierCurveTo(cp1x, cp1y, cp2x, cp2y, x, y));
        Ok(())
    }
    fn arcTo(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, radius: f64) -> IDLResult<()> {
        self.WithPath(|path| path.arcTo(x1, y1, x2, y2, radius))
            .map_err(crate::path_2d::Exception)
    }
    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64) -> IDLResult<()> {
        self.WithPath(|path| path.rect(x, y, w, h));
        Ok(())
    }
    fn roundRect(&mut self, x: f64, y: f64, w: f64, h: f64, radii: Vec<HostValue>) -> IDLResult<()> {
        let context = IDLContext {
            interface: CONTEXT_2D_INTERFACE,
            member: "roundRect",
            operation: IDLOperation::Call,
            argument: 5,
            type_name: "DOMPointInit",
        };
        let radii = radii
            .iter()
            .map(|radius| crate::path_2d::Radius(radius, &context))
            .collect::<IDLResult<Vec<_>>>()?;
        self.WithPath(|path| path.roundRect(x, y, w, h, &radii))
            .map_err(crate::path_2d::Exception)
    }
    fn roundRect_1(&mut self, x: f64, y: f64, w: f64, h: f64, radii: HostValue) -> IDLResult<()> {
        let context = IDLContext {
            interface: CONTEXT_2D_INTERFACE,
            member: "roundRect",
            operation: IDLOperation::Call,
            argument: 5,
            type_name: "DOMPointInit",
        };
        let radius = crate::path_2d::Radius(&radii, &context)?;
        self.WithPath(|path| path.roundRectSingle(x, y, w, h, radius))
            .map_err(crate::path_2d::Exception)
    }
    fn arc(
        &mut self,
        x: f64,
        y: f64,
        radius: f64,
        start_angle: f64,
        end_angle: f64,
        anticlockwise: bool,
    ) -> IDLResult<()> {
        self.WithPath(|path| path.arc(x, y, radius, start_angle, end_angle, anticlockwise))
            .map_err(crate::path_2d::Exception)
    }
    #[allow(clippy::too_many_arguments)]
    fn ellipse(
        &mut self,
        x: f64,
        y: f64,
        radius_x: f64,
        radius_y: f64,
        rotation: f64,
        start_angle: f64,
        end_angle: f64,
        anticlockwise: bool,
    ) -> IDLResult<()> {
        self.WithPath(|path| {
            path.ellipse(x, y, radius_x, radius_y, rotation, start_angle, end_angle, anticlockwise)
        })
        .map_err(crate::path_2d::Exception)
    }
}

/// The native side of the generated CanvasGradient.
struct GradientBinding(Rc<CanvasGradientObject>);

impl CanvasGradientImpl for GradientBinding {
    /// CanvasGradient::addColorStop.
    fn addColorStop(&mut self, offset: f64, color: DOMString) -> IDLResult<()> {
        self.0 .0.addColorStop(offset, &color.ToText()).map_err(Exception)
    }
}

/// The native side of the generated CanvasPattern.
struct PatternBinding(Rc<CanvasPatternObject>);

impl CanvasPatternImpl for PatternBinding {
    /// CanvasPattern::setTransform(DOMMatrix2DInit).
    fn setTransform(&mut self, transform: DOMMatrix2DInit) -> IDLResult<()> {
        let matrix = crate::path_2d::FromMatrix2D(&transform)?;
        self.0 .0.setTransform(matrix);
        Ok(())
    }
}

/// The native side of the generated TextMetrics.
struct TextMetricsBinding(Rc<TextMetricsObject>);

impl TextMetricsImpl for TextMetricsBinding {
    fn width(&self) -> IDLResult<f64> {
        Ok(self.0 .0.width)
    }
    fn actualBoundingBoxLeft(&self) -> IDLResult<f64> {
        Ok(self.0 .0.actualBoundingBoxLeft)
    }
    fn actualBoundingBoxRight(&self) -> IDLResult<f64> {
        Ok(self.0 .0.actualBoundingBoxRight)
    }
    fn fontBoundingBoxAscent(&self) -> IDLResult<f64> {
        Ok(self.0 .0.fontBoundingBoxAscent)
    }
    fn fontBoundingBoxDescent(&self) -> IDLResult<f64> {
        Ok(self.0 .0.fontBoundingBoxDescent)
    }
    fn actualBoundingBoxAscent(&self) -> IDLResult<f64> {
        Ok(self.0 .0.actualBoundingBoxAscent)
    }
    fn actualBoundingBoxDescent(&self) -> IDLResult<f64> {
        Ok(self.0 .0.actualBoundingBoxDescent)
    }
    fn hangingBaseline(&self) -> IDLResult<f64> {
        Ok(self.0 .0.hangingBaseline)
    }
    fn alphabeticBaseline(&self) -> IDLResult<f64> {
        Ok(self.0 .0.alphabeticBaseline)
    }
    fn ideographicBaseline(&self) -> IDLResult<f64> {
        Ok(self.0 .0.ideographicBaseline)
    }
}

/// The native side of the generated ImageData (its constructors and
/// attributes; `data` needs the realm runtime and is answered by
/// [`PrepareCanvas2DMember`] before the dispatch).
struct ImageDataBinding<'a, S: Path2DStore + ?Sized> {
    store: &'a S,
    object: Option<Rc<ImageDataObject>>,
}

impl<S: Path2DStore + ?Sized> ImageDataBinding<'_, S> {
    fn Object(&self) -> IDLResult<&Rc<ImageDataObject>> {
        self.object
            .as_ref()
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }
    fn New(&self, buffer: ImageDataBuffer) -> HostObjectRef {
        Wrap(self.store, Rc::new(ImageDataObject::new(buffer)))
    }
}

impl<S: Path2DStore + ?Sized> ImageDataImpl for ImageDataBinding<'_, S> {
    /// ImageData(sw, sh) (image_data.cc ValidateAndCreate): a zero
    /// dimension is an IndexSizeError.
    fn Constructor(&mut self, sw: u32, sh: u32) -> IDLResult<HostObjectRef> {
        if sw == 0 {
            return Err(IDLException::DOM(
                "IndexSizeError",
                "The source width is zero or not a number.",
            ));
        }
        if sh == 0 {
            return Err(IDLException::DOM(
                "IndexSizeError",
                "The source height is zero or not a number.",
            ));
        }
        let buffer = ImageDataBuffer::Create(sw, sh).map_err(Exception)?;
        Ok(self.New(buffer))
    }
    fn Constructor_1(&mut self, sw: u32, sh: u32, _settings: ImageDataSettings) -> IDLResult<HostObjectRef> {
        self.Constructor(sw, sh)
    }
    /// ImageData(Uint8ClampedArray data, sw[, sh]). The bytes cross as a
    /// copy (the buffer-source wire), so the new ImageData's `data` is a new
    /// array with the same pixels rather than `data` itself.
    fn Constructor_2(
        &mut self,
        data: webapi_bindings::idl::IDLBufferSource,
        sw: u32,
        sh: Option<u32>,
        _settings: ImageDataSettings,
    ) -> IDLResult<HostObjectRef> {
        let buffer = ImageDataBuffer::FromData(data.to_vec(), sw, sh).map_err(Exception)?;
        Ok(self.New(buffer))
    }
    fn width(&self) -> IDLResult<u32> {
        Ok(self.Object()?.width)
    }
    fn height(&self) -> IDLResult<u32> {
        Ok(self.Object()?.height)
    }
    fn colorSpace(&self) -> IDLResult<PredefinedColorSpace> {
        self.Object()?;
        Ok(PredefinedColorSpace::Srgb)
    }
    /// Answered with the realm runtime before the dispatch.
    fn data(&self) -> IDLResult<HostValue> {
        Err(IDLException::TypeError("Illegal invocation".into()))
    }
}

// ---------------------------------------------------------------------------
// Routing.

fn IllegalInvocation() -> HostResult {
    HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation")
}

/// Whether interface `interface` declares `member` (its mixins included).
fn DeclaresMember(interface: &str, member: &str) -> bool {
    match interface {
        CONTEXT_2D_INTERFACE if AVAILABLE => crate::idl::CanvasRenderingContext2D_INTERFACE.Member(member).is_some(),
        GRADIENT_INTERFACE if AVAILABLE => crate::idl::CanvasGradient_INTERFACE.Member(member).is_some(),
        PATTERN_INTERFACE if AVAILABLE => crate::idl::CanvasPattern_INTERFACE.Member(member).is_some(),
        TEXT_METRICS_INTERFACE if AVAILABLE => crate::idl::TextMetrics_INTERFACE.Member(member).is_some(),
        IMAGE_DATA_INTERFACE if CanvasModules::AVAILABLE.image_data => crate::idl::ImageData_INTERFACE.Member(member).is_some(),
        OFFSCREEN_CONTEXT_2D_INTERFACE if AVAILABLE => crate::idl::OffscreenCanvasRenderingContext2D_INTERFACE
            .Member(member)
            .is_some(),
        OFFSCREEN_CANVAS_INTERFACE if CanvasModules::AVAILABLE.offscreen => crate::idl::OffscreenCanvas_INTERFACE.Member(member).is_some(),
        IMAGE_BITMAP_INTERFACE if CanvasModules::AVAILABLE.image_bitmap => crate::idl::ImageBitmap_INTERFACE.Member(member).is_some(),
        BITMAP_RENDERER_INTERFACE if CanvasModules::AVAILABLE.image_bitmap => {
            crate::idl::ImageBitmapRenderingContext_INTERFACE.Member(member).is_some()
        }
        _ => false,
    }
}

/// The interface of this module whose object wrapper `id` is.
fn InterfaceOf<S: Path2DStore + ?Sized>(store: &S, id: u64) -> Option<&'static str> {
    let object = store.ScriptObject(id)?;
    let name = object.ScriptInterfaceName();
    INTERFACES.contains(&name).then_some(name)
}

/// `value` with its object reference in the store's namespace (`local`).
fn Localize(value: &HostValue, local: &dyn Fn(&HostValue) -> Option<u64>) -> HostValue {
    // An object argument may cross as a retained wrapper reference; `local`
    // resolves either form (and nothing for a primitive).
    match local(value) {
        Some(id) => HostValue::Object(HostObjectRef { id }),
        None => value.clone(),
    }
}

/// Run one generated member of this module's interfaces on wrapper
/// `receiver` (0 for a constructor) with the realm runtime.
#[allow(clippy::too_many_arguments)]
fn Run<S: crate::CanvasStore + ?Sized>(
    store: &S,
    document: &RefCell<DOM>,
    services: &crate::CanvasServices,
    interface: &'static str,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
    runtime: &mut dyn JavaScriptHostRuntime,
) -> HostResult {
    let result = match interface {
        // OffscreenCanvasRenderingContext2D's members are
        // BaseRenderingContext2D's: they run through the 2D binding.
        CONTEXT_2D_INTERFACE | OFFSCREEN_CONTEXT_2D_INTERFACE if AVAILABLE => {
            let Some(object) = ObjectOf::<CanvasRenderingContext2DObject, S>(store, receiver) else {
                return IllegalInvocation();
            };
            let mut binding = Canvas2DBinding {
                store,
                object,
                document,
                runtime,
            };
            crate::idl::DispatchCanvasRenderingContext2D(&mut binding, operation, member, arguments)
        }
        GRADIENT_INTERFACE if AVAILABLE => {
            let Some(object) = ObjectOf::<CanvasGradientObject, S>(store, receiver) else {
                return IllegalInvocation();
            };
            crate::idl::DispatchCanvasGradient(&mut GradientBinding(object), operation, member, arguments)
        }
        PATTERN_INTERFACE if AVAILABLE => {
            let Some(object) = ObjectOf::<CanvasPatternObject, S>(store, receiver) else {
                return IllegalInvocation();
            };
            crate::idl::DispatchCanvasPattern(&mut PatternBinding(object), operation, member, arguments)
        }
        TEXT_METRICS_INTERFACE if AVAILABLE => {
            let Some(object) = ObjectOf::<TextMetricsObject, S>(store, receiver) else {
                return IllegalInvocation();
            };
            crate::idl::DispatchTextMetrics(&mut TextMetricsBinding(object), operation, member, arguments)
        }
        IMAGE_DATA_INTERFACE if CanvasModules::AVAILABLE.image_data => {
            let object = ObjectOf::<ImageDataObject, S>(store, receiver);
            if operation != IDLOperation::Construct {
                let Some(object) = object.as_ref() else {
                    return IllegalInvocation();
                };
                // ImageData::data: the one Uint8ClampedArray (created with the
                // realm runtime on first read).
                if operation == IDLOperation::Get && member == "data" {
                    return object.Data(runtime);
                }
            }
            let mut binding = ImageDataBinding { store, object };
            crate::idl::DispatchImageData(&mut binding, operation, member, arguments)
        }
        OFFSCREEN_CANVAS_INTERFACE if CanvasModules::AVAILABLE.offscreen => crate::offscreen_canvas::Run(
            store, services, receiver, operation, member, arguments, runtime,
        ),
        IMAGE_BITMAP_INTERFACE if CanvasModules::AVAILABLE.image_bitmap => {
            let Some(object) = ObjectOf::<crate::image_bitmap::ImageBitmapObject, S>(store, receiver) else {
                return IllegalInvocation();
            };
            crate::idl::DispatchImageBitmap(
                &mut crate::image_bitmap::ImageBitmapBinding(object),
                operation,
                member,
                arguments,
            )
        }
        BITMAP_RENDERER_INTERFACE if CanvasModules::AVAILABLE.image_bitmap => {
            let Some(object) = ObjectOf::<
                crate::image_bitmap_rendering_context::ImageBitmapRenderingContextObject,
                S,
            >(store, receiver) else {
                return IllegalInvocation();
            };
            let mut binding =
                crate::image_bitmap_rendering_context::BitmapRendererBinding { store, object };
            crate::idl::DispatchImageBitmapRenderingContext(&mut binding, operation, member, arguments)
        }
        _ => None,
    };
    result
        .filter(|result| result.handled)
        .unwrap_or_else(IllegalInvocation)
}

/// The generated members (attribute getters and setters, operations and
/// ImageData's constructor) of CanvasRenderingContext2D, CanvasGradient,
/// CanvasPattern, TextMetrics and ImageData on the Window store's wrappers,
/// prepared as a continuation that runs with the realm runtime once every
/// host and document borrow is released. `local` resolves a receiver or an
/// object argument to its id in the store's namespace (resolved here, as
/// it borrows the bindings); `document` is the Window's Document, whose
/// elements CanvasImageSource arguments name. `None` for any other call.
pub fn PrepareCanvas2DMember<S: crate::CanvasStore>(
    store: &Rc<S>,
    document: &Rc<RefCell<DOM>>,
    services: &crate::CanvasServices,
    call: &HostCall<'_>,
    local: &dyn Fn(&HostValue) -> Option<u64>,
) -> Option<HostContinuation> {
    let (interface, receiver, operation, member, arguments): (
        &'static str,
        u64,
        IDLOperation,
        String,
        Vec<HostValue>,
    ) = match GeneratedCall::Read(call)? {
        GeneratedCall::Construct { interface, arguments } if interface == IMAGE_DATA_INTERFACE => (
            IMAGE_DATA_INTERFACE,
            0,
            IDLOperation::Construct,
            "constructor".into(),
            arguments.to_vec(),
        ),
        // new OffscreenCanvas(width, height).
        GeneratedCall::Construct { interface, arguments } if interface == OFFSCREEN_CANVAS_INTERFACE => (
            OFFSCREEN_CANVAS_INTERFACE,
            0,
            IDLOperation::Construct,
            "constructor".into(),
            arguments.to_vec(),
        ),
        GeneratedCall::Getter {
            receiver,
            interface,
            member,
        } => {
            let id = local(receiver)?;
            let own = InterfaceOf(&**store, id)?;
            if own != interface || !DeclaresMember(own, member) {
                return None;
            }
            (own, id, IDLOperation::Get, member.into(), Vec::new())
        }
        GeneratedCall::Setter {
            receiver,
            interface,
            member,
            value,
        } => {
            let id = local(receiver)?;
            let own = InterfaceOf(&**store, id)?;
            if own != interface || !DeclaresMember(own, member) {
                return None;
            }
            (own, id, IDLOperation::Set, member.into(), vec![Localize(value, local)])
        }
        GeneratedCall::Operation {
            receiver,
            member,
            arguments,
        } => {
            if member.starts_with("__") {
                return None;
            }
            let id = local(receiver)?;
            let own = InterfaceOf(&**store, id)?;
            if !DeclaresMember(own, member) {
                return None;
            }
            (
                own,
                id,
                IDLOperation::Call,
                member.into(),
                arguments.iter().map(|value| Localize(value, local)).collect(),
            )
        }
        _ => return None,
    };
    let enabled = match interface {
        IMAGE_DATA_INTERFACE => services.modules.image_data,
        IMAGE_BITMAP_INTERFACE | BITMAP_RENDERER_INTERFACE => services.modules.image_bitmap,
        OFFSCREEN_CANVAS_INTERFACE => services.modules.offscreen,
        OFFSCREEN_CONTEXT_2D_INTERFACE => services.modules.drawing && services.modules.offscreen,
        _ => services.modules.drawing,
    };
    if !enabled {
        return None;
    }
    let store = store.clone();
    let document = document.clone();
    let services = services.clone();
    Some(Box::new(move |runtime| {
        Run(
            &*store,
            &document,
            &services,
            interface,
            receiver,
            operation,
            &member,
            &arguments,
            runtime,
        )
    }))
}
