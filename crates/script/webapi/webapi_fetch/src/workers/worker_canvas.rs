//! The dedicated worker's canvas (Blink core/offscreencanvas,
//! modules/canvas/offscreencanvas2d, core/imagebitmap,
//! modules/canvas/imagebitmap and the canvas2d mixins
//! [Exposed=(Window,Worker)] at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15):
//! the natives under the bootstrap part `worker_canvas.js`, over the same
//! `canvas` engine objects the Window binds (OffscreenCanvas,
//! CanvasRenderingContext2D, ImageBitmap, ImageBitmapRenderingContext,
//! CanvasGradient, CanvasPattern, Path2D), on the worker thread.
//!
//! The part performs the Web IDL conversions (overloads, unions,
//! dictionaries, enumerations) and calls `__workerCanvas(operation, ...)`
//! with converted arguments; script objects hold the native objects' ids
//! and release them when collected. A DOMException crosses as
//! `[1, name, message]`, a value as `[0, value]`; a TypeError or RangeError
//! is thrown here.
//!
//! The canvas resource provider factory and the text services are the
//! embedding's ([`crate::doors::WorkerCanvasServices`], created on the
//! worker thread): an OffscreenCanvas in a worker has no element, so its
//! fonts resolve over the default style and its text shapes over the
//! worker's own FontCache.
//!
//! Frames: an OffscreenCanvas that came from a placeholder canvas
//! (transferControlToOffscreen, then transferred to this worker) pushes its
//! frame to the placeholder at the end of every worker task in which its
//! context drew and after the animation frame callbacks
//! (OffscreenCanvas::PushFrameIfNeeded, CanvasResourceDispatcher::
//! PostImageToPlaceholder): the frame is the context's immutable snapshot,
//! shared by `Arc` with the placeholder, which shows it at its next paint.
//!
//! Structured serialization: ImageBitmap writes kImageBitmapTag /
//! kImageBitmapTransferTag with its pixels (the Window's payload, see
//! `webapi::dom_bindings::script_value_serializer`), OffscreenCanvas
//! kOffscreenCanvasTransferTag with its size and placeholder id.

use std::cell::{Cell, RefCell};
use foundation::IdMap;
use std::rc::Rc;
use std::sync::Arc;

use canvas::canvas_2d::{Canvas2DContextFactory, Canvas2DHost, Canvas2DShapedText, CanvasRenderingContext2D};
use canvas::canvas_gradient::CanvasGradient;
use canvas::canvas_path::{CanvasPath, CanvasRoundRectRadius};
use canvas::canvas_pattern::{Canvas2DImage, Canvas2DImageAlpha, CanvasPattern};
use canvas::canvas_rendering_context_2d_state::Canvas2DFont;
use canvas::canvas_style::CanvasStyle;
use canvas::draw_element_image::{DrawElementImageError, DrawElementImageGeometryHost};
use canvas::image_bitmap::{
    ColorSpaceConversionOption, ImageBitmap, ImageBitmapOptions, ImageOrientationOption,
    NormalizedCropRect, PremultiplyAlphaOption, ResizeQualityOption, SourceOrientation,
};
use canvas::image_bitmap_rendering_context::{ImageBitmapRenderingContext, ImageBitmapRenderingContextFactory};
use canvas::image_data::ImageDataBuffer;
use canvas::offscreen_canvas::{OffscreenCanvas, OffscreenCanvasSourceImage};
use canvas::offscreen_canvas_placeholder::OffscreenCanvasPlaceholder;
use canvas::path_2d::Path2D;
use canvas::{
    CanvasContextCreationAttributesCore, CanvasContextType, CanvasElementIdentity, CanvasException,
    PublishedCanvasChildRecord,
};
use javascript::javascript_runtime::{HostResult, HostValue, JavaScriptExceptionKind, JavaScriptNull};

use crate::doors::WorkerCanvasServices;
use webapi_bindings::bootstrap::{CanvasModules, CANVAS_2D_AVAILABLE};

/// One failure of a canvas operation: a DOMException the part throws, or
/// a TypeError / RangeError thrown here.
enum Fail {
    DOM(&'static str, String),
    Type(String),
    Range(String),
}

type Outcome = Result<HostValue, Fail>;

fn Illegal() -> Fail {
    Fail::Type("Illegal invocation".into())
}

/// The ExceptionState of a canvas engine exception.
fn FromException(exception: CanvasException) -> Fail {
    match exception {
        CanvasException::IndexSizeError(message) => Fail::DOM("IndexSizeError", message),
        CanvasException::SyntaxError(message) => Fail::DOM("SyntaxError", message),
        CanvasException::InvalidStateError(message) => Fail::DOM("InvalidStateError", message),
        CanvasException::SecurityError(message) => Fail::DOM("SecurityError", message),
        CanvasException::NotSupportedError(message) => Fail::DOM("NotSupportedError", message),
        CanvasException::RangeError(message) => Fail::Range(message),
        CanvasException::TypeError(message) => Fail::Type(message),
        CanvasException::UnknownError(message) => Fail::DOM("UnknownError", message),
        CanvasException::NotReadableError(message) => Fail::DOM("NotReadableError", message),
    }
}

fn Num(args: &[HostValue], index: usize) -> f64 {
    match args.get(index) {
        Some(HostValue::Number(number)) => *number,
        Some(HostValue::Boolean(flag)) => f64::from(u8::from(*flag)),
        _ => f64::NAN,
    }
}
/// An already converted `long` / `unsigned long` argument.
fn Int(args: &[HostValue], index: usize) -> i32 {
    let number = Num(args, index);
    if number.is_finite() {
        number as i32
    } else {
        0
    }
}
fn U32(args: &[HostValue], index: usize) -> u32 {
    let number = Num(args, index);
    if number.is_finite() && number > 0.0 {
        number.min(u32::MAX as f64) as u32
    } else {
        0
    }
}
fn Id(args: &[HostValue], index: usize) -> u64 {
    let number = Num(args, index);
    if number.is_finite() && number > 0.0 {
        number as u64
    } else {
        0
    }
}
fn Flag(args: &[HostValue], index: usize) -> bool {
    matches!(args.get(index), Some(HostValue::Boolean(true)))
}
fn Text(args: &[HostValue], index: usize) -> String {
    match args.get(index) {
        Some(HostValue::String(text)) => text.clone(),
        Some(HostValue::String16(units)) => String::from_utf16_lossy(units),
        _ => String::new(),
    }
}
fn Bytes(args: &[HostValue], index: usize) -> Arc<[u8]> {
    match args.get(index) {
        Some(HostValue::Bytes(bytes)) => bytes.clone(),
        _ => Arc::from(Vec::new()),
    }
}
fn Numbers(values: &[f64]) -> HostValue {
    HostValue::Array(values.iter().map(|value| HostValue::Number(*value)).collect())
}
fn Null() -> HostValue {
    HostValue::Null(JavaScriptNull)
}
fn Undefined() -> HostValue {
    HostValue::default()
}

/// The Canvas2DHost of a worker's OffscreenCanvas (OffscreenCanvas as
/// CanvasRenderingContextHost on a WorkerGlobalScope): no element and no
/// Document; fonts and text are the embedding's worker text services.
/// DidDraw needs no notification: the worker pushes placeholder frames at
/// the end of its task (needs_push_frame_ is the context's revision).
struct WorkerCanvas2DHost {
    text: Option<Rc<dyn Canvas2DHost>>,
}
impl DrawElementImageGeometryHost for WorkerCanvas2DHost {
    fn CanvasIdentity(&self) -> CanvasElementIdentity {
        CanvasElementIdentity(0)
    }
    /// OffscreenCanvas::getElementTransform: "Elements cannot be drawn into
    /// an OffscreenCanvas."
    fn VerifyElementEligibility(&self, _element: CanvasElementIdentity) -> Result<(), DrawElementImageError> {
        Err(DrawElementImageError::OffscreenCanvas)
    }
    fn UpdateDrawnElementGeometry(&self, _element: CanvasElementIdentity, _transform: gfx::Transform, _hit_order: bool) {}
}
impl Canvas2DHost for WorkerCanvas2DHost {
    fn HasDocumentView(&self) -> bool {
        false
    }
    fn CanvasDrawElementEnabled(&self) -> bool {
        false
    }
    fn ElementCanvasTransformEnabled(&self) -> bool {
        false
    }
    fn GetChildPaintRecord(&self, _element: CanvasElementIdentity) -> Option<PublishedCanvasChildRecord> {
        None
    }
    fn DidDraw(&self) {}
    fn ResolveFont(&self, font: &str) -> Option<Canvas2DFont> {
        self.text.as_ref()?.ResolveFont(font)
    }
    fn ShapeText(
        &self,
        font: &Canvas2DFont,
        text: &[u16],
        direction: foundation::TextDirection,
    ) -> Option<Canvas2DShapedText> {
        self.text.as_ref()?.ShapeText(font, text, direction)
    }
}

/// A worker OffscreenCanvas and the id of its context's script object.
struct WorkerOffscreenCanvas {
    canvas: Rc<OffscreenCanvas>,
    context: Cell<Option<u64>>,
}

/// One native object a worker script object holds by id.
enum CanvasObject {
    Canvas(Rc<WorkerOffscreenCanvas>),
    Context2D(CanvasRenderingContext2D),
    BitmapContext(ImageBitmapRenderingContext),
    Bitmap(Rc<ImageBitmap>),
    Gradient(Rc<CanvasGradient>),
    Pattern(Rc<CanvasPattern>),
    Path(Rc<RefCell<Path2D>>),
}

/// The worker global scope's canvas objects by id.
#[derive(Default)]
pub struct WorkerCanvases {
    encoder: Option<canvas::canvas_async_blob_creator::CanvasEncoder>,
    modules: CanvasModules,
    images: Option<Arc<dyn image_decoders::ImageProvider>>,
    services: RefCell<Option<WorkerCanvasServices>>,
    host: RefCell<Option<Rc<dyn Canvas2DHost>>>,
    objects: RefCell<IdMap<u64, CanvasObject>>,
    next_id: Cell<u64>,
}

/// createImageBitmap's usable source frame.
enum BitmapSource {
    Image(Canvas2DImage, SourceOrientation),
    Nothing,
}

impl WorkerCanvases {
    pub(super) fn new(
        images: Option<Arc<dyn image_decoders::ImageProvider>>,
        modules: CanvasModules,
        encoder: Option<canvas::canvas_async_blob_creator::CanvasEncoder>,
    ) -> Self {
        Self { images, modules, encoder, ..Default::default() }
    }

    /// The worker thread's canvas services (WorkerThreadHost::
    /// CreateWorkerCanvasServices), bound when the global scope starts.
    pub fn BindServices(&self, services: Option<WorkerCanvasServices>) {
        let host: Option<Rc<dyn Canvas2DHost>> = services.as_ref().map(|services| {
            Rc::new(WorkerCanvas2DHost {
                text: services.text.clone(),
            }) as Rc<dyn Canvas2DHost>
        });
        *self.host.borrow_mut() = host;
        *self.services.borrow_mut() = services;
    }

    fn Insert(&self, object: CanvasObject) -> u64 {
        let id = self.next_id.get() + 1;
        self.next_id.set(id);
        self.objects.borrow_mut().insert(id, object);
        id
    }

    fn Canvas(&self, id: u64) -> Result<Rc<WorkerOffscreenCanvas>, Fail> {
        match self.objects.borrow().get(&id) {
            Some(CanvasObject::Canvas(canvas)) => Ok(canvas.clone()),
            _ => Err(Illegal()),
        }
    }
    fn Context2D(&self, id: u64) -> Result<CanvasRenderingContext2D, Fail> {
        match self.objects.borrow().get(&id) {
            Some(CanvasObject::Context2D(context)) => Ok(context.clone()),
            _ => Err(Illegal()),
        }
    }
    fn Bitmap(&self, id: u64) -> Result<Rc<ImageBitmap>, Fail> {
        match self.objects.borrow().get(&id) {
            Some(CanvasObject::Bitmap(bitmap)) => Ok(bitmap.clone()),
            _ => Err(Illegal()),
        }
    }
    fn Path(&self, id: u64) -> Result<Rc<RefCell<Path2D>>, Fail> {
        match self.objects.borrow().get(&id) {
            Some(CanvasObject::Path(path)) => Ok(path.clone()),
            _ => Err(Fail::Type("The provided value is not of type 'Path2D'.".into())),
        }
    }

    /// The id of an existing gradient or pattern object (fillStyle's
    /// getter returns the same object), or a new one.
    fn StyleId(&self, style: &CanvasStyle) -> Option<(&'static str, u64)> {
        let found = self.objects.borrow().iter().find_map(|(id, object)| match (style, object) {
            (CanvasStyle::Gradient(style), CanvasObject::Gradient(object)) if Rc::ptr_eq(style, object) => {
                Some(("g", *id))
            }
            (CanvasStyle::Pattern(style), CanvasObject::Pattern(object)) if Rc::ptr_eq(style, object) => {
                Some(("p", *id))
            }
            _ => None,
        });
        if found.is_some() {
            return found;
        }
        match style {
            CanvasStyle::Gradient(gradient) => Some(("g", self.Insert(CanvasObject::Gradient(gradient.clone())))),
            CanvasStyle::Pattern(pattern) => Some(("p", self.Insert(CanvasObject::Pattern(pattern.clone())))),
            CanvasStyle::Color(_) => None,
        }
    }

    /// The new ImageBitmap object of `image`: `[id, width, height]`.
    fn BitmapValue(&self, bitmap: ImageBitmap) -> HostValue {
        let (width, height) = (bitmap.width(), bitmap.height());
        let id = self.Insert(CanvasObject::Bitmap(Rc::new(bitmap)));
        Numbers(&[id as f64, f64::from(width), f64::from(height)])
    }

    /// OffscreenCanvas::PushFrameIfNeeded for every canvas of the worker
    /// that has a placeholder, at the end of a task or animation frame
    /// (CanvasRenderingContext::DidProcessTask / the BeginFrame's
    /// FinalizeFrame): each new frame moves to its placeholder.
    pub fn PushFrames(&self) {
        if !CanvasModules::AVAILABLE.offscreen || !self.modules.offscreen {
            return;
        }
        let canvases: Vec<Rc<OffscreenCanvas>> = self
            .objects
            .borrow()
            .values()
            .filter_map(|object| match object {
                CanvasObject::Canvas(canvas) if canvas.canvas.HasPlaceholderCanvas() => Some(canvas.canvas.clone()),
                _ => None,
            })
            .collect();
        for canvas in canvases {
            canvas.PushFrameIfNeeded(true);
        }
    }

    /// WorkerGlobalScope::Dispose: the objects go with the realm.
    pub fn Clear(&self) {
        let objects = std::mem::take(&mut *self.objects.borrow_mut());
        drop(objects);
        self.host.borrow_mut().take();
        self.services.borrow_mut().take();
    }

    /// One `__workerCanvas` call. `request_frame` is the worker's
    /// BeginFrameProvider::RequestBeginFrame.
    pub fn Invoke(&self, args: &[HostValue], request_frame: &dyn Fn()) -> HostResult {
        let operation = Text(args, 0);
        let args = args.get(1..).unwrap_or(&[]);
        let outcome = match operation.as_str() {
            "requestFrame" => {
                request_frame();
                Ok(Undefined())
            }
            "release" => {
                let removed = self.objects.borrow_mut().remove(&Id(args, 0));
                drop(removed);
                Ok(Undefined())
            }
            operation if CanvasModules::AVAILABLE.offscreen && self.modules.offscreen && operation.starts_with("canvas") => self.CanvasOperation(operation, args),
            operation if CanvasModules::AVAILABLE.image_bitmap && self.modules.image_bitmap && operation.starts_with("bitmap") => self.BitmapOperation(operation, args),
            "createImageBitmap" if CanvasModules::AVAILABLE.image_bitmap && self.modules.image_bitmap => self.CreateImageBitmap(args),
            _ if !CANVAS_2D_AVAILABLE || !self.modules.drawing => Err(Illegal()),
            "ctx" => self.ContextOperation(args),
            "gradientAddColorStop" => self.GradientAddColorStop(args),
            "patternSetTransform" => match self.objects.borrow().get(&Id(args, 0)) {
                Some(CanvasObject::Pattern(pattern)) => {
                    pattern.setTransform([1, 2, 3, 4, 5, 6].map(|index| Num(args, index)));
                    Ok(Undefined())
                }
                _ => Err(Illegal()),
            },
            "pathCreate" => self.PathCreate(args),
            "path" => {
                let path = match self.Path(Id(args, 0)) {
                    Ok(path) => path,
                    Err(error) => return Self::Finish(Err(error)),
                };
                let member = Text(args, 1);
                let result = PathOperation(path.borrow_mut().CanvasPath(), &member, args.get(2..).unwrap_or(&[]));
                result.map(|()| Undefined())
            }
            "pathAddPath" => self.PathAddPath(args),
            _ => Err(Illegal()),
        };
        Self::Finish(outcome)
    }

    fn Finish(outcome: Outcome) -> HostResult {
        match outcome {
            Ok(value) => HostResult {
                value: HostValue::Array(vec![HostValue::Number(0.0), value]),
                ..Default::default()
            },
            Err(Fail::DOM(name, message)) => HostResult {
                value: HostValue::Array(vec![
                    HostValue::Number(1.0),
                    HostValue::String(name.into()),
                    HostValue::String(message),
                ]),
                ..Default::default()
            },
            Err(Fail::Type(message)) => HostResult::Failure(JavaScriptExceptionKind::kTypeError, message),
            Err(Fail::Range(message)) => HostResult::Failure(JavaScriptExceptionKind::kRangeError, message),
        }
    }

    // -----------------------------------------------------------------
    // OffscreenCanvas (offscreen_canvas.cc, offscreen_canvas_module.cc).

    fn CanvasOperation(&self, operation: &str, args: &[HostValue]) -> Outcome {
        match operation {
            // OffscreenCanvas(width, height) (OffscreenCanvas::Create).
            "canvasCreate" => {
                let canvas = OffscreenCanvas::new(U32(args, 0), U32(args, 1), None);
                Ok(HostValue::Number(self.Insert(CanvasObject::Canvas(Rc::new(WorkerOffscreenCanvas {
                    canvas,
                    context: Cell::new(None),
                }))) as f64))
            }
            // V8ScriptValueDeserializer's kOffscreenCanvasTransferTag: a
            // canvas of the transferred size that keeps its placeholder.
            "canvasAdopt" => {
                let placeholder = OffscreenCanvasPlaceholder::FromId(Id(args, 2));
                let canvas = OffscreenCanvas::WithPlaceholder(U32(args, 0), U32(args, 1), None, placeholder);
                Ok(HostValue::Number(self.Insert(CanvasObject::Canvas(Rc::new(WorkerOffscreenCanvas {
                    canvas,
                    context: Cell::new(None),
                }))) as f64))
            }
            "canvasSize" => {
                let canvas = self.Canvas(Id(args, 0))?;
                Ok(Numbers(&[f64::from(canvas.canvas.Width()), f64::from(canvas.canvas.Height())]))
            }
            // OffscreenCanvas::setWidth / setHeight -> SetSize.
            "canvasSetSize" => {
                let canvas = self.Canvas(Id(args, 0))?;
                canvas.canvas.SetSize(U32(args, 1), U32(args, 2));
                Ok(Undefined())
            }
            "canvasIsNeutered" => Ok(HostValue::Boolean(self.Canvas(Id(args, 0))?.canvas.IsNeutered())),
            // OffscreenCanvasModule::getContext: `[context id, kind]`, or
            // null for an unsupported type or another existing context.
            "canvasGetContext" => self.GetContext(args),
            // OffscreenCanvas::transferToImageBitmap.
            "canvasTransferToImageBitmap" => {
                let canvas = self.Canvas(Id(args, 0))?;
                let image = canvas.canvas.TransferToImageBitmap().map_err(FromException)?;
                Ok(self.BitmapValue(ImageBitmap::FromImage(image)))
            }
            // OffscreenCanvas::convertToBlob's checks and readback, then
            // CanvasAsyncBlobCreator's encoding: `[bytes, type]`.
            "canvasConvertToBlob" if CanvasModules::AVAILABLE.encoding && self.modules.encoding => {
                let canvas = self.Canvas(Id(args, 0))?;
                let image = canvas.canvas.ConvertToBlobImage().map_err(FromException)?;
                let mime_type = canvas::canvas_async_blob_creator::ToEncodingMimeType(&Text(args, 1));
                let quality = Num(args, 2);
                let Some((mime_type, bytes)) = self.encoder.and_then(|encode| encode(&image, mime_type, quality)) else {
                    return Err(Fail::DOM("EncodingError", "Encoding of the source image has failed.".into()));
                };
                Ok(HostValue::Array(vec![
                    HostValue::Bytes(Arc::from(bytes)),
                    HostValue::String(mime_type.into()),
                ]))
            }
            // V8ScriptValueSerializer::WriteDOMObject's OffscreenCanvas
            // checks (the message of a canvas that cannot move), then the
            // payload fields `[width, height, placeholder id]`.
            "canvasSerialize" => {
                let canvas = self.Canvas(Id(args, 0))?;
                if canvas.canvas.IsNeutered() {
                    return Err(Fail::DOM(
                        "DataCloneError",
                        "An OffscreenCanvas could not be transferred because it was detached.".into(),
                    ));
                }
                if canvas.canvas.ContextType().is_some() {
                    return Err(Fail::DOM(
                        "DataCloneError",
                        "An OffscreenCanvas could not be transferred because it had a rendering context.".into(),
                    ));
                }
                Ok(Numbers(&[
                    f64::from(canvas.canvas.Width()),
                    f64::from(canvas.canvas.Height()),
                    canvas.canvas.Placeholder().map_or(0.0, |placeholder| placeholder.Id() as f64),
                ]))
            }
            // FinalizeTransfer: OffscreenCanvas::SetNeutered.
            "canvasNeuter" => {
                let canvas = self.Canvas(Id(args, 0))?;
                if canvas.canvas.ContextType().is_none() && !canvas.canvas.IsNeutered() {
                    canvas.canvas.SetNeutered();
                }
                Ok(Undefined())
            }
            _ => Err(Illegal()),
        }
    }

    fn GetContext(&self, args: &[HostValue]) -> Outcome {
        let canvas = self.Canvas(Id(args, 0))?;
        if canvas.canvas.IsNeutered() {
            return Err(Fail::DOM("InvalidStateError", "OffscreenCanvas object is detached".into()));
        }
        let Some(context_type) = CanvasContextType::FromContextId(&Text(args, 1)) else {
            return Ok(Null());
        };
        if let Some(existing) = canvas.canvas.ContextType() {
            if existing != context_type {
                return Ok(Null());
            }
            if let Some(id) = canvas.context.get() {
                return Ok(Numbers(&[id as f64]));
            }
        }
        let attributes = CanvasContextCreationAttributesCore {
            alpha: Flag(args, 2),
            desynchronized: Flag(args, 3),
            desynchronized_specified: Flag(args, 3),
            ..Default::default()
        };
        let object = match context_type {
            CanvasContextType::Canvas2D if CANVAS_2D_AVAILABLE && self.modules.drawing => {
                let (Some(host), Some(backend)) = (
                    self.host.borrow().clone(),
                    self.services.borrow().as_ref().map(|services| services.backend.clone()),
                ) else {
                    return Ok(Null());
                };
                let mut factory = Canvas2DContextFactory::new(host, backend);
                if !canvas.canvas.GetCanvasRenderingContext(&mut factory, context_type, attributes) {
                    return Ok(Null());
                }
                let Some(context) = factory.TakeCreated().or_else(|| canvas.canvas.RenderingContext2D()) else {
                    return Ok(Null());
                };
                CanvasObject::Context2D(context)
            }
            CanvasContextType::BitmapRenderer => {
                let mut factory = ImageBitmapRenderingContextFactory::default();
                if !canvas.canvas.GetCanvasRenderingContext(&mut factory, context_type, attributes) {
                    return Ok(Null());
                }
                let Some(context) = factory.TakeCreated().or_else(|| canvas.canvas.BitmapRenderingContext()) else {
                    return Ok(Null());
                };
                CanvasObject::BitmapContext(context)
            }
            // OffscreenCanvasModule's WebGL / WebGPU factories: the worker
            // has no GPU context engine.
            _ => return Ok(Null()),
        };
        let id = self.Insert(object);
        canvas.context.set(Some(id));
        Ok(Numbers(&[id as f64]))
    }

    // -----------------------------------------------------------------
    // ImageBitmap (image_bitmap.cc) and its serialization.

    fn BitmapOperation(&self, operation: &str, args: &[HostValue]) -> Outcome {
        match operation {
            "bitmapSize" => {
                let bitmap = self.Bitmap(Id(args, 0))?;
                Ok(Numbers(&[f64::from(bitmap.width()), f64::from(bitmap.height())]))
            }
            "bitmapClose" => {
                self.Bitmap(Id(args, 0))?.close();
                Ok(Undefined())
            }
            // V8ScriptValueSerializer::WriteDOMObject's ImageBitmap: the
            // whole payload, tag first (kImageBitmapTag, or
            // kImageBitmapTransferTag for a transferred bitmap).
            "bitmapSerialize" => {
                let bitmap = self.Bitmap(Id(args, 0))?;
                let transfer = Flag(args, 1);
                let error = |message: &str| Err(Fail::DOM("DataCloneError", message.into()));
                if bitmap.IsNeutered() {
                    return error("An ImageBitmap is detached and could not be cloned.");
                }
                if !bitmap.OriginClean() {
                    return error(if transfer {
                        "Non-origin-clean ImageBitmap cannot be transferred."
                    } else {
                        "Non-origin-clean ImageBitmap cannot be cloned."
                    });
                }
                let Some(image) = bitmap.BitmapImage() else {
                    return error("An ImageBitmap could not be read successfully.");
                };
                let length = image.width as usize * image.height as usize * 4;
                let Some(pixels) = image.pixels.get(..length) else {
                    return error("An ImageBitmap could not be read successfully.");
                };
                let mut payload = Vec::with_capacity(length + 25);
                payload.push(if transfer {
                    javascript::serialized_script_value::script_value_serializer::serialization_tag::kImageBitmapTransferTag
                } else {
                    javascript::serialized_script_value::script_value_serializer::serialization_tag::kImageBitmapTag
                });
                payload.extend_from_slice(&u32::from(image.alpha == Canvas2DImageAlpha::Premultiplied).to_le_bytes());
                payload.extend_from_slice(&u32::from(image.origin_clean).to_le_bytes());
                payload.extend_from_slice(&image.width.to_le_bytes());
                payload.extend_from_slice(&image.height.to_le_bytes());
                payload.extend_from_slice(&(length as u64).to_le_bytes());
                payload.extend_from_slice(pixels);
                Ok(HostValue::Bytes(Arc::from(payload)))
            }
            // V8ScriptValueDeserializer::ReadDOMObject's ImageBitmap (the
            // payload after its tag): `[id, width, height]`.
            "bitmapDeserialize" => {
                let bytes = Bytes(args, 0);
                let mut reader = PayloadReader { bytes: &bytes, offset: 0 };
                let unable = || Fail::DOM("DataCloneError", "Unable to deserialize cloned data.".into());
                let premultiplied = reader.Uint32().ok_or_else(unable)? != 0;
                let origin_clean = reader.Uint32().ok_or_else(unable)? != 0;
                let width = reader.Uint32().ok_or_else(unable)?;
                let height = reader.Uint32().ok_or_else(unable)?;
                let pixels = reader.Raw().ok_or_else(unable)?.to_vec();
                let alpha = if premultiplied {
                    Canvas2DImageAlpha::Premultiplied
                } else {
                    Canvas2DImageAlpha::Unpremultiplied
                };
                let image = Canvas2DImage::new(width, height, Arc::new(pixels.into()), alpha, origin_clean).ok_or_else(unable)?;
                Ok(self.BitmapValue(ImageBitmap::FromImage(image)))
            }
            // FinalizeTransfer: ImageBitmap::Transfer.
            "bitmapNeuter" => {
                let _ = self.Bitmap(Id(args, 0))?.Transfer();
                Ok(Undefined())
            }
            // ImageBitmapRenderingContext::transferFromImageBitmap (a null
            // bitmap id resets the output bitmap).
            "bitmapContextTransfer" => {
                let context = match self.objects.borrow().get(&Id(args, 0)) {
                    Some(CanvasObject::BitmapContext(context)) => context.clone(),
                    _ => return Err(Illegal()),
                };
                let bitmap = match Id(args, 1) {
                    0 => None,
                    id => Some(self.Bitmap(id)?),
                };
                context.transferFromImageBitmap(bitmap.as_deref()).map_err(FromException)?;
                Ok(Undefined())
            }
            _ => Err(Illegal()),
        }
    }

    /// ImageBitmapFactories::CreateImageBitmap (image_bitmap_factories.cc
    /// :180-272) after the part's conversions: the source (`bitmap`, id;
    /// `canvas`, id; `imagedata`, width, height, bytes; `blob`, bytes),
    /// the crop rect (a flag and sx, sy, sw, sh) and the ImageBitmapOptions
    /// (orientation, premultiplyAlpha, colorSpaceConversion, resizeWidth
    /// and resizeHeight (-1: absent), resizeQuality). `[id, width,
    /// height]`.
    fn CreateImageBitmap(&self, args: &[HostValue]) -> Outcome {
        const NOT_USABLE: &str = "The image source is not usable.";
        let source_error = |message: &str| Fail::DOM("InvalidStateError", message.into());
        let check_size = |width: u32, height: u32| -> Result<(), Fail> {
            if width == 0 {
                return Err(source_error("The image source's width is 0."));
            }
            if height == 0 {
                return Err(source_error("The image source's height is 0."));
            }
            Ok(())
        };
        let kind = Text(args, 0);
        let crop_rect = Flag(args, 4).then(|| NormalizedCropRect(Int(args, 5), Int(args, 6), Int(args, 7), Int(args, 8)));
        let option = |index: usize| Text(args, index);
        let resize = |index: usize| {
            let value = Num(args, index);
            (value.is_finite() && value >= 0.0).then(|| value as u32)
        };
        let options = ImageBitmapOptions {
            image_orientation: match option(9).as_str() {
                "flipY" => ImageOrientationOption::FlipY,
                "none" => ImageOrientationOption::None,
                _ => ImageOrientationOption::FromImage,
            },
            premultiply_alpha: match option(10).as_str() {
                "none" => PremultiplyAlphaOption::None,
                "premultiply" => PremultiplyAlphaOption::Premultiply,
                _ => PremultiplyAlphaOption::Default,
            },
            color_space_conversion: match option(11).as_str() {
                "none" => ColorSpaceConversionOption::None,
                _ => ColorSpaceConversionOption::Default,
            },
            resize_width: resize(12),
            resize_height: resize(13),
            resize_quality: match option(14).as_str() {
                "pixelated" => ResizeQualityOption::Pixelated,
                "medium" => ResizeQualityOption::Medium,
                "high" => ResizeQualityOption::High,
                _ => ResizeQualityOption::Low,
            },
        };
        // CheckUsability and the source's frame.
        let source = match kind.as_str() {
            "bitmap" => {
                let bitmap = self.Bitmap(Id(args, 1))?;
                let Some(image) = bitmap.BitmapImage() else {
                    return Err(source_error(NOT_USABLE));
                };
                BitmapSource::Image(image, 1)
            }
            "canvas" => {
                let canvas = self.Canvas(Id(args, 1))?;
                if canvas.canvas.IsNeutered() {
                    return Err(source_error(NOT_USABLE));
                }
                check_size(canvas.canvas.Width(), canvas.canvas.Height())?;
                match canvas.canvas.GetSourceImageForCanvas() {
                    OffscreenCanvasSourceImage::Image(image) => BitmapSource::Image(image, 1),
                    _ => BitmapSource::Nothing,
                }
            }
            // ImageBitmap(ImageData*): its unpremultiplied pixels.
            "imagedata" => {
                let (width, height) = (U32(args, 1), U32(args, 2));
                check_size(width, height)?;
                let bytes = Bytes(args, 3);
                match Canvas2DImage::new(width, height, Arc::new(bytes.to_vec().into()), Canvas2DImageAlpha::Unpremultiplied, true) {
                    Some(image) => BitmapSource::Image(image, 1),
                    None => BitmapSource::Nothing,
                }
            }
            // ImageBitmapFactories::CreateImageBitmapFromBlob: the
            // ImageBitmapLoader's decode (in the call on this thread).
            "blob" => match DecodeBlob(self.images.as_deref(), Bytes(args, 1)) {
                Some((image, orientation)) => BitmapSource::Image(image, orientation),
                None => return Err(source_error("The source image could not be decoded.")),
            },
            _ => return Err(Illegal()),
        };
        if let Some(crop) = crop_rect {
            if crop.width == 0 || crop.height == 0 {
                return Err(Fail::Range(format!(
                    "The crop rect {} is 0.",
                    if crop.width != 0 { "height" } else { "width" }
                )));
            }
        }
        if options.resize_width == Some(0) || options.resize_height == Some(0) {
            return Err(source_error("The options's resizeWidth or resizeHeight is 0."));
        }
        let bitmap = match source {
            BitmapSource::Image(image, orientation) => ImageBitmap::Create(&image, orientation, crop_rect, &options),
            BitmapSource::Nothing => None,
        };
        let Some(bitmap) = bitmap else {
            return Err(source_error("The ImageBitmap could not be allocated."));
        };
        Ok(self.BitmapValue(bitmap))
    }

    // -----------------------------------------------------------------
    // CanvasGradient, Path2D.

    fn GradientAddColorStop(&self, args: &[HostValue]) -> Outcome {
        let gradient = match self.objects.borrow().get(&Id(args, 0)) {
            Some(CanvasObject::Gradient(gradient)) => gradient.clone(),
            _ => return Err(Illegal()),
        };
        gradient.addColorStop(Num(args, 1), &Text(args, 2)).map_err(FromException)?;
        Ok(Undefined())
    }

    /// Path2D(), Path2D(Path2D), Path2D(DOMString).
    fn PathCreate(&self, args: &[HostValue]) -> Outcome {
        let path = match Text(args, 0).as_str() {
            "path" => Path2D::FromPath2D(&self.Path(Id(args, 1))?.borrow()),
            "string" => Path2D::FromPathData(&Text(args, 1)),
            _ => Path2D::new(),
        };
        Ok(HostValue::Number(self.Insert(CanvasObject::Path(Rc::new(RefCell::new(path)))) as f64))
    }

    /// Path2D::addPath(path, transform): the part validated the
    /// DOMMatrix2DInit (DOMMatrixReadOnly::fromMatrix2D).
    fn PathAddPath(&self, args: &[HostValue]) -> Outcome {
        let path = self.Path(Id(args, 0))?;
        let other = self.Path(Id(args, 1))?.borrow().GetPath();
        path.borrow_mut().addPath(&other, [2, 3, 4, 5, 6, 7].map(|index| Num(args, index)));
        Ok(Undefined())
    }

    // -----------------------------------------------------------------
    // OffscreenCanvasRenderingContext2D (BaseRenderingContext2D and the
    // canvas2d mixins).

    /// The frame of a CanvasImageSource (`bitmap` or `canvas` and its id).
    fn SourceImage(&self, kind: &str, id: u64, pattern: bool) -> Result<Option<Canvas2DImage>, Fail> {
        let detached = || Fail::DOM("InvalidStateError", "The image source is detached".into());
        match kind {
            "bitmap" => self.Bitmap(id)?.BitmapImage().map(Some).ok_or_else(detached),
            "canvas" => {
                let canvas = self.Canvas(id)?;
                let source = &canvas.canvas;
                if source.IsNeutered() {
                    return Err(detached());
                }
                if source.Width() == 0 || source.Height() == 0 {
                    return Err(Fail::DOM(
                        "InvalidStateError",
                        "The image argument is an OffscreenCanvas element with a width or height of 0.".into(),
                    ));
                }
                Ok(match source.GetSourceImageForCanvas() {
                    OffscreenCanvasSourceImage::Image(image) => Some(image),
                    OffscreenCanvasSourceImage::NoContext if pattern => {
                        canvas::image_bitmap::MakeBlankImage(source.Width(), source.Height())
                    }
                    _ => None,
                })
            }
            _ => Err(Fail::Type("The provided value is not of type 'CanvasImageSource'.".into())),
        }
    }

    fn StyleValue(&self, style: CanvasStyle) -> HostValue {
        match self.StyleId(&style) {
            Some((kind, id)) => HostValue::Array(vec![HostValue::String(kind.into()), HostValue::Number(id as f64)]),
            None => match style {
                CanvasStyle::Color(color) => HostValue::Array(vec![
                    HostValue::String("c".into()),
                    HostValue::String(color.SerializeAsCanvasColor()),
                ]),
                _ => Null(),
            },
        }
    }

    fn SetStyle(&self, context: &CanvasRenderingContext2D, fill: bool, args: &[HostValue]) -> Outcome {
        let style = match Text(args, 0).as_str() {
            "c" => {
                let text = Text(args, 1);
                if fill {
                    context.setFillStyleString(&text);
                } else {
                    context.setStrokeStyleString(&text);
                }
                return Ok(Undefined());
            }
            "g" => match self.objects.borrow().get(&Id(args, 1)) {
                Some(CanvasObject::Gradient(gradient)) => CanvasStyle::Gradient(gradient.clone()),
                _ => return Ok(Undefined()),
            },
            "p" => match self.objects.borrow().get(&Id(args, 1)) {
                Some(CanvasObject::Pattern(pattern)) => CanvasStyle::Pattern(pattern.clone()),
                _ => return Ok(Undefined()),
            },
            _ => return Ok(Undefined()),
        };
        if fill {
            context.setFillStyle(style);
        } else {
            context.setStrokeStyle(style);
        }
        Ok(Undefined())
    }

    /// `ctx, context id, member, ...arguments`.
    fn ContextOperation(&self, args: &[HostValue]) -> Outcome {
        let context = self.Context2D(Id(args, 0))?;
        let member = Text(args, 1);
        let a = args.get(2..).unwrap_or(&[]);
        let n = |index: usize| Num(a, index);
        let winding = |index: usize| {
            let text = Text(a, index);
            if text == "evenodd" { "evenodd".to_owned() } else { "nonzero".to_owned() }
        };
        let none = Ok(Undefined());
        match member.as_str() {
            // CanvasState.
            "save" => { context.save(); none }
            "restore" => { context.restore(); none }
            "reset" => { context.reset(); none }
            "isContextLost" => Ok(HostValue::Boolean(context.IsContextLost())),
            // CanvasTransform.
            "scale" => { context.scale(n(0), n(1)); none }
            "rotate" => { context.rotate(n(0)); none }
            "translate" => { context.translate(n(0), n(1)); none }
            "transform" => { context.transform(n(0), n(1), n(2), n(3), n(4), n(5)); none }
            "setTransform" => { context.setTransform(n(0), n(1), n(2), n(3), n(4), n(5)); none }
            "resetTransform" => { context.resetTransform(); none }
            "getTransform" => Ok(Numbers(&context.getTransform())),
            // CanvasCompositing, CanvasImageSmoothing, CanvasFilters.
            "globalAlpha" => Ok(HostValue::Number(context.globalAlpha())),
            "setGlobalAlpha" => { context.setGlobalAlpha(n(0)); none }
            "globalCompositeOperation" => Ok(HostValue::String(context.globalCompositeOperation())),
            "setGlobalCompositeOperation" => { context.setGlobalCompositeOperation(&Text(a, 0)); none }
            "imageSmoothingEnabled" => Ok(HostValue::Boolean(context.imageSmoothingEnabled())),
            "setImageSmoothingEnabled" => { context.setImageSmoothingEnabled(Flag(a, 0)); none }
            "imageSmoothingQuality" => Ok(HostValue::String(context.imageSmoothingQuality().into())),
            "setImageSmoothingQuality" => { context.setImageSmoothingQuality(&Text(a, 0)); none }
            "filter" => Ok(HostValue::String(context.filter())),
            "setFilter" => { context.setFilter(&Text(a, 0)); none }
            // CanvasFillStrokeStyles.
            "strokeStyle" => Ok(self.StyleValue(context.strokeStyle())),
            "fillStyle" => Ok(self.StyleValue(context.fillStyle())),
            "setStrokeStyle" => self.SetStyle(&context, false, a),
            "setFillStyle" => self.SetStyle(&context, true, a),
            "createLinearGradient" => {
                let gradient = context.createLinearGradient(n(0), n(1), n(2), n(3));
                Ok(HostValue::Number(self.Insert(CanvasObject::Gradient(gradient)) as f64))
            }
            "createRadialGradient" => {
                let gradient = context
                    .createRadialGradient(n(0), n(1), n(2), n(3), n(4), n(5))
                    .map_err(FromException)?;
                Ok(HostValue::Number(self.Insert(CanvasObject::Gradient(gradient)) as f64))
            }
            "createConicGradient" => {
                let gradient = context.createConicGradient(n(0), n(1), n(2));
                Ok(HostValue::Number(self.Insert(CanvasObject::Gradient(gradient)) as f64))
            }
            // createPattern(image, repetition): null for a source with no
            // frame yet.
            "createPattern" => {
                let Some(image) = self.SourceImage(&Text(a, 0), Id(a, 1), true)? else {
                    return Ok(Null());
                };
                let repetition = match a.get(2) {
                    Some(HostValue::Null(_)) | None => None,
                    _ => Some(Text(a, 2)),
                };
                let pattern = context.createPattern(image, repetition.as_deref()).map_err(FromException)?;
                Ok(HostValue::Number(self.Insert(CanvasObject::Pattern(pattern)) as f64))
            }
            // CanvasShadowStyles.
            "shadowOffsetX" => Ok(HostValue::Number(context.shadowOffsetX())),
            "setShadowOffsetX" => { context.setShadowOffsetX(n(0)); none }
            "shadowOffsetY" => Ok(HostValue::Number(context.shadowOffsetY())),
            "setShadowOffsetY" => { context.setShadowOffsetY(n(0)); none }
            "shadowBlur" => Ok(HostValue::Number(context.shadowBlur())),
            "setShadowBlur" => { context.setShadowBlur(n(0)); none }
            "shadowColor" => Ok(HostValue::String(context.shadowColor())),
            "setShadowColor" => { context.setShadowColor(&Text(a, 0)); none }
            // CanvasRect.
            "clearRect" => { context.clearRect(n(0), n(1), n(2), n(3)); none }
            "fillRect" => { context.fillRect(n(0), n(1), n(2), n(3)); none }
            "strokeRect" => { context.strokeRect(n(0), n(1), n(2), n(3)); none }
            // CanvasDrawPath.
            "beginPath" => { context.beginPath(); none }
            "fill" => { context.fill(&winding(0)); none }
            "fillPath" => {
                let path = self.Path(Id(a, 0))?.borrow().GetPath();
                context.fillPath(&path, &winding(1));
                none
            }
            "stroke" => { context.stroke(); none }
            "strokePath" => {
                let path = self.Path(Id(a, 0))?.borrow().GetPath();
                context.strokePath(&path);
                none
            }
            "clip" => { context.clip(&winding(0)); none }
            "clipPath" => {
                let path = self.Path(Id(a, 0))?.borrow().GetPath();
                context.clipPath(&path, &winding(1));
                none
            }
            "isPointInPath" => Ok(HostValue::Boolean(context.isPointInPath(n(0), n(1), &winding(2)))),
            "isPointInPathWith" => {
                let path = self.Path(Id(a, 0))?.borrow().GetPath();
                Ok(HostValue::Boolean(context.isPointInPathWithPath(&path, n(1), n(2), &winding(3))))
            }
            "isPointInStroke" => Ok(HostValue::Boolean(context.isPointInStroke(n(0), n(1)))),
            "isPointInStrokeWith" => {
                let path = self.Path(Id(a, 0))?.borrow().GetPath();
                Ok(HostValue::Boolean(context.isPointInStrokeWithPath(&path, n(1), n(2))))
            }
            // CanvasDrawImage: source kind and id, the argument count (3,
            // 5 or 9), then the numbers.
            "drawImage" => {
                let Some(image) = self.SourceImage(&Text(a, 0), Id(a, 1), false)? else {
                    return none;
                };
                let values: Vec<f64> = (3..a.len()).map(n).collect();
                let (width, height) = (f64::from(image.width), f64::from(image.height));
                let ([sx, sy, sw, sh], [dx, dy, dw, dh]) = match values.as_slice() {
                    [dx, dy] => ([0.0, 0.0, width, height], [*dx, *dy, width, height]),
                    [dx, dy, dw, dh] => ([0.0, 0.0, width, height], [*dx, *dy, *dw, *dh]),
                    [sx, sy, sw, sh, dx, dy, dw, dh] => ([*sx, *sy, *sw, *sh], [*dx, *dy, *dw, *dh]),
                    _ => return none,
                };
                context.drawImage(&image, sx, sy, sw, sh, dx, dy, dw, dh);
                none
            }
            // CanvasText and CanvasTextDrawingStyles.
            "fillText" | "strokeText" => {
                let max_width = Flag(a, 3).then(|| n(4));
                if member == "fillText" {
                    context.fillText(&Text(a, 0), n(1), n(2), max_width);
                } else {
                    context.strokeText(&Text(a, 0), n(1), n(2), max_width);
                }
                none
            }
            "measureText" => {
                let metrics = context.measureText(&Text(a, 0));
                Ok(Numbers(&[
                    metrics.width,
                    metrics.actualBoundingBoxLeft,
                    metrics.actualBoundingBoxRight,
                    metrics.fontBoundingBoxAscent,
                    metrics.fontBoundingBoxDescent,
                    metrics.actualBoundingBoxAscent,
                    metrics.actualBoundingBoxDescent,
                    metrics.emHeightAscent,
                    metrics.emHeightDescent,
                    metrics.hangingBaseline,
                    metrics.alphabeticBaseline,
                    metrics.ideographicBaseline,
                ]))
            }
            "font" => Ok(HostValue::String(context.font())),
            "setFont" => { context.setFont(&Text(a, 0)); none }
            "textAlign" => Ok(HostValue::String(context.textAlign().into())),
            "setTextAlign" => { context.setTextAlign(&Text(a, 0)); none }
            "textBaseline" => Ok(HostValue::String(context.textBaseline().into())),
            "setTextBaseline" => { context.setTextBaseline(&Text(a, 0)); none }
            "direction" => Ok(HostValue::String(context.direction().into())),
            "setDirection" => { context.setDirection(&Text(a, 0)); none }
            // CanvasPathDrawingStyles.
            "lineWidth" => Ok(HostValue::Number(context.lineWidth())),
            "setLineWidth" => { context.setLineWidth(n(0)); none }
            "lineCap" => Ok(HostValue::String(context.lineCap().into())),
            "setLineCap" => { context.setLineCap(&Text(a, 0)); none }
            "lineJoin" => Ok(HostValue::String(context.lineJoin().into())),
            "setLineJoin" => { context.setLineJoin(&Text(a, 0)); none }
            "miterLimit" => Ok(HostValue::Number(context.miterLimit())),
            "setMiterLimit" => { context.setMiterLimit(n(0)); none }
            "setLineDash" => {
                let dash: Vec<f64> = (0..a.len()).map(n).collect();
                context.setLineDash(&dash);
                none
            }
            "getLineDash" => Ok(Numbers(&context.getLineDash())),
            "lineDashOffset" => Ok(HostValue::Number(context.lineDashOffset())),
            "setLineDashOffset" => { context.setLineDashOffset(n(0)); none }
            // CanvasImageData: `[width, height, bytes]` of the
            // unpremultiplied pixels.
            "getImageData" => {
                let buffer = context
                    .getImageData(Int(a, 0), Int(a, 1), Int(a, 2), Int(a, 3))
                    .map_err(FromException)?;
                Ok(HostValue::Array(vec![
                    HostValue::Number(f64::from(buffer.width)),
                    HostValue::Number(f64::from(buffer.height)),
                    HostValue::Bytes(Arc::from(buffer.data)),
                ]))
            }
            // putImageData(width, height, bytes, dx, dy[, has dirty, x, y,
            // width, height]).
            "putImageData" => {
                let data = ImageDataBuffer {
                    width: U32(a, 0),
                    height: U32(a, 1),
                    data: Bytes(a, 2).to_vec(),
                };
                let dirty = Flag(a, 5).then(|| [Int(a, 6), Int(a, 7), Int(a, 8), Int(a, 9)]);
                context.putImageData(&data, Int(a, 3), Int(a, 4), dirty).map_err(FromException)?;
                none
            }
            // CanvasPath on the context's current default path.
            member => context
                .WithPath(|path| PathOperation(path, member, a))
                .map(|()| Undefined()),
        }
    }
}

/// One CanvasPath member (canvas_path.cc) on `path`; roundRect's radii are
/// triples (DOMPointInit flag, x or the radius, y).
fn PathOperation(path: &mut CanvasPath, member: &str, a: &[HostValue]) -> Result<(), Fail> {
    let n = |index: usize| Num(a, index);
    let result = match member {
        "closePath" => {
            path.closePath();
            Ok(())
        }
        "moveTo" => {
            path.moveTo(n(0), n(1));
            Ok(())
        }
        "lineTo" => {
            path.lineTo(n(0), n(1));
            Ok(())
        }
        "quadraticCurveTo" => {
            path.quadraticCurveTo(n(0), n(1), n(2), n(3));
            Ok(())
        }
        "bezierCurveTo" => {
            path.bezierCurveTo(n(0), n(1), n(2), n(3), n(4), n(5));
            Ok(())
        }
        "arcTo" => path.arcTo(n(0), n(1), n(2), n(3), n(4)),
        "rect" => {
            path.rect(n(0), n(1), n(2), n(3));
            Ok(())
        }
        "roundRect" => {
            let radii: Vec<CanvasRoundRectRadius> = a
                .get(4..)
                .unwrap_or(&[])
                .chunks(3)
                .map(|radius| {
                    if Flag(radius, 0) {
                        CanvasRoundRectRadius::DOMPointInit {
                            x: Num(radius, 1),
                            y: Num(radius, 2),
                        }
                    } else {
                        CanvasRoundRectRadius::UnrestrictedDouble(Num(radius, 1))
                    }
                })
                .collect();
            path.roundRect(n(0), n(1), n(2), n(3), &radii)
        }
        "arc" => path.arc(n(0), n(1), n(2), n(3), n(4), Flag(a, 5)),
        "ellipse" => path.ellipse(n(0), n(1), n(2), n(3), n(4), n(5), n(6), Flag(a, 7)),
        _ => return Err(Illegal()),
    };
    result.map_err(|exception| FromException(exception.into()))
}

/// A Blob's bytes decoded (DecodeImageOnDecoderThread: the decoder selected
/// by sniffing, frame 0, its orientation).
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
    // ResolvePromiseOnOriginalThread: image->SetOriginClean(true).
    let image = Canvas2DImage::new(decoded.width, decoded.height, Arc::new(decoded.rgba8.into()), alpha, true)?;
    Some((image, orientation))
}

/// V8ScriptValueDeserializer's fixed-width little-endian field reads.
struct PayloadReader<'a> {
    bytes: &'a [u8],
    offset: usize,
}
impl<'a> PayloadReader<'a> {
    fn Take(&mut self, count: usize) -> Option<&'a [u8]> {
        let end = self.offset.checked_add(count).filter(|end| *end <= self.bytes.len())?;
        let bytes = &self.bytes[self.offset..end];
        self.offset = end;
        Some(bytes)
    }
    fn Uint32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.Take(4)?.try_into().ok()?))
    }
    fn Raw(&mut self) -> Option<&'a [u8]> {
        let count = u64::from_le_bytes(self.Take(8)?.try_into().ok()?);
        self.Take(usize::try_from(count).ok()?)
    }
}
