//! OffscreenCanvas's script face (Blink core/offscreencanvas/
//! offscreen_canvas.idl and modules/canvas/offscreencanvas/
//! offscreen_canvas_module.{idl,cc} at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) over the canvas engine's
//! OffscreenCanvas (`canvas::offscreen_canvas`).
//!
//! An OffscreenCanvas is an EventTarget native object of the Window's
//! wrapper store (its listener records live in the facade's host graph:
//! [`crate::CanvasStore::CreateEventTarget`]). It owns its context object:
//! getContext returns the same OffscreenCanvasRenderingContext2D (a
//! [`CanvasRenderingContext2DObject`], bound by the 2D binding) or
//! ImageBitmapRenderingContext object on every call. The 2D context comes
//! from the Page's `create_offscreen_canvas_2d` door
//! ([`crate::CanvasServices`]), with the placeholder canvas's DOM node id
//! for an OffscreenCanvas made by transferControlToOffscreen, so the Page
//! schedules the placeholder's frame on each draw.
//!
//! An OffscreenCanvas transfers (the facade's `script_value_serializer`:
//! kOffscreenCanvasTransferTag) with its size and its placeholder canvas
//! (the engine's OffscreenCanvasPlaceholder id): to a dedicated worker,
//! whose own canvas objects (`webapi_fetch::workers::worker_canvas`) draw
//! and push frames to the placeholder from the worker thread, or to another
//! Window realm of the thread.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use canvas::offscreen_canvas::OffscreenCanvas;
use canvas::CanvasContextType;
use interaction::events::EventTarget;
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptExceptionKind, JavaScriptHostRuntime,
    JavaScriptNull,
};
use webapi_bindings::idl::{IDLException, IDLExceptionData, IDLOperation, IDLResult};

use crate::canvas_rendering_context_2d::{CanvasRenderingContext2DObject, Exception, ObjectOf};
use crate::idl::{
    CanvasContextCreationAttributesModule, ImageEncodeOptions, OffscreenCanvasImpl,
    OffscreenRenderingContextType,
};
use crate::image_bitmap::ImageBitmapObject;
use crate::image_bitmap_rendering_context::ImageBitmapRenderingContextObject;
use crate::{CanvasServices, CanvasStore};

/// The interface this module binds.
pub const OFFSCREEN_CANVAS_INTERFACE: &str = "OffscreenCanvas";

/// The Window store's OffscreenCanvas: the engine canvas, its EventTarget
/// and its context's script object. The wrapper identity is the engine
/// canvas's.
pub struct OffscreenCanvasObject {
    pub canvas: Rc<OffscreenCanvas>,
    target: Rc<EventTarget>,
    /// The context object getContext returned (the canvas owns its
    /// context, OffscreenCanvas::context_).
    context: RefCell<Option<Rc<dyn ScriptNativeObject>>>,
}

impl ScriptNativeObject for OffscreenCanvasObject {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptIdentity(&self) -> usize {
        Rc::as_ptr(&self.canvas) as *const () as usize
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        OFFSCREEN_CANVAS_INTERFACE
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        Some(self.target.clone())
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Some(context) = self.context.borrow().clone() {
            visit(context);
        }
    }
}

/// A new OffscreenCanvas object of `store` over `canvas`
/// (OffscreenCanvas::Create): its wrapper.
pub fn CreateOffscreenCanvasObject<S: CanvasStore + ?Sized>(
    store: &S,
    canvas: Rc<OffscreenCanvas>,
) -> HostObjectRef {
    let id = store.Allocate();
    let object: Rc<dyn ScriptNativeObject> = Rc::new(OffscreenCanvasObject {
        canvas,
        target: store.CreateEventTarget(id),
        context: RefCell::new(None),
    });
    store.StoreAt(id, object);
    HostObjectRef { id }
}

/// HTMLCanvasElementModule::transferControlToOffscreen
/// (html_canvas_element_module.cc TransferControlToOffscreenInternal) on
/// the canvas element state `owner` (DOM node id `canvas_id`): the new
/// OffscreenCanvas whose placeholder is the canvas, or the
/// InvalidStateError of a canvas with a context or already transferred.
pub fn TransferControlToOffscreen<S: CanvasStore + ?Sized>(
    store: &S,
    owner: &RefCell<canvas::HTMLCanvasElementState>,
    canvas_id: u64,
) -> IDLResult<HostObjectRef> {
    let offscreen = owner
        .borrow_mut()
        .TransferControlToOffscreen(canvas_id)
        .map_err(Exception)?;
    Ok(CreateOffscreenCanvasObject(store, offscreen))
}

/// ScriptPromiseResolver::Resolve on a new resolver.
pub(crate) fn Resolved(runtime: &mut dyn JavaScriptHostRuntime, value: HostValue) -> IDLResult<HostValue> {
    Completed(runtime.PromiseResolve(&value))
}

/// The value of a runtime call, or the exception it threw.
fn Completed(result: HostResult) -> IDLResult<HostValue> {
    if result.thrown.is_some() || result.exception.is_some() {
        return Err(IDLException::Script(webapi_bindings::idl::ScriptException {
            thrown: result.thrown,
            exception: result.exception,
        }));
    }
    Ok(result.value)
}

/// A promise rejected with `error` (Web IDL: an exception of a
/// promise-returning operation rejects its promise; ExceptionToRejectPromiseScope).
/// `prefix` is the operation's ExceptionContext ("Failed to execute ...").
pub(crate) fn RejectPromise<S: CanvasStore + ?Sized>(
    store: &S,
    runtime: &mut dyn JavaScriptHostRuntime,
    prefix: &str,
    error: IDLException,
) -> IDLResult<HostValue> {
    let with_prefix = |message: &str| {
        if javascript::javascript_runtime::HasExceptionContext(message) {
            message.to_owned()
        } else {
            format!("{prefix}: {message}")
        }
    };
    let reason = match error.Data() {
        Some(IDLExceptionData::TypeError(message)) => {
            runtime.NewError(JavaScriptExceptionKind::kTypeError, &with_prefix(message))
        }
        Some(IDLExceptionData::RangeError(message)) => {
            runtime.NewError(JavaScriptExceptionKind::kRangeError, &with_prefix(message))
        }
        Some(IDLExceptionData::DOMException { name, message }) => {
            store.Exception(name, &with_prefix(message))
        }
        _ => error.IntoThrown()?,
    };
    let capability = runtime.NewPromiseCapability().map_err(|exception| {
        IDLException::Script(webapi_bindings::idl::ScriptException {
            thrown: None,
            exception: Some(exception),
        })
    })?;
    Completed(runtime.CallValue(
        &HostValue::JavaScriptFunction(capability.reject.clone()),
        &HostValue::default(),
        &[reason],
    ))?;
    Ok(capability.promise)
}

/// The native side of the generated OffscreenCanvas for one receiver
/// (`object` None for the constructor).
pub struct OffscreenCanvasBinding<'a, S: CanvasStore + ?Sized> {
    store: &'a S,
    object: Option<Rc<OffscreenCanvasObject>>,
    services: &'a CanvasServices,
    runtime: &'a mut dyn JavaScriptHostRuntime,
}

impl<S: CanvasStore + ?Sized> OffscreenCanvasBinding<'_, S> {
    fn Object(&self) -> IDLResult<&Rc<OffscreenCanvasObject>> {
        self.object
            .as_ref()
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }
    fn Canvas(&self) -> IDLResult<&Rc<OffscreenCanvas>> {
        Ok(&self.Object()?.canvas)
    }

    /// The context object of `object` (its existing one when the canvas
    /// already has that context).
    fn ContextValue(&self, context: Rc<dyn ScriptNativeObject>) -> HostValue {
        HostValue::Object(HostObjectRef {
            id: self.store.EnsureObject(context),
        })
    }

    /// OffscreenCanvas::GetCanvasRenderingContext for `context_type`, with
    /// its context object.
    fn GetContext(
        &mut self,
        context_type: CanvasContextType,
        attributes: canvas::CanvasContextCreationAttributesCore,
    ) -> IDLResult<HostValue> {
        let object = self.Object()?.clone();
        let null = HostValue::Null(JavaScriptNull);
        if let Some(existing) = object.canvas.ContextType() {
            if existing != context_type {
                return Ok(null);
            }
            if let Some(context) = object.context.borrow().clone() {
                return Ok(self.ContextValue(context));
            }
        }
        let context: Rc<dyn ScriptNativeObject> = match context_type {
            CanvasContextType::Canvas2D if crate::canvas_rendering_context_2d::AVAILABLE => {
                let Some(create) = self.services.create_offscreen_canvas_2d.as_ref() else {
                    return Ok(null);
                };
                let Some(mut factory) = create(object.canvas.PlaceholderCanvasId()) else {
                    return Ok(null);
                };
                if !object
                    .canvas
                    .GetCanvasRenderingContext(&mut factory, context_type, attributes)
                {
                    return Ok(null);
                }
                let Some(context) = factory
                    .TakeCreated()
                    .or_else(|| object.canvas.RenderingContext2D())
                else {
                    return Ok(null);
                };
                Rc::new(CanvasRenderingContext2DObject::Offscreen(
                    context,
                    Rc::downgrade(&object),
                ))
            }
            CanvasContextType::BitmapRenderer => {
                let mut factory =
                    canvas::image_bitmap_rendering_context::ImageBitmapRenderingContextFactory::default();
                if !object
                    .canvas
                    .GetCanvasRenderingContext(&mut factory, context_type, attributes)
                {
                    return Ok(null);
                }
                let Some(context) = factory
                    .TakeCreated()
                    .or_else(|| object.canvas.BitmapRenderingContext())
                else {
                    return Ok(null);
                };
                // OffscreenCanvas::DidDraw of a placeholder's canvas asks for
                // the placeholder's next frame.
                if let (Some(placeholder), Some(did_draw)) =
                    (object.canvas.PlaceholderCanvasId(), self.services.did_draw.clone())
                {
                    context.SetDidDraw(Rc::new(move || did_draw(placeholder)));
                }
                Rc::new(ImageBitmapRenderingContextObject::Offscreen(
                    context,
                    Rc::downgrade(&object),
                ))
            }
            // OffscreenCanvasModule's WebGL / WebGPU factories: Rechrom's
            // WebGL contexts are bound to canvas elements, so an
            // OffscreenCanvas has none.
            _ => return Ok(null),
        };
        *object.context.borrow_mut() = Some(context.clone());
        let value = self.ContextValue(context);
        // Publish the canvas -> context and context -> canvas edges.
        let traced: Rc<dyn ScriptNativeObject> = object;
        self.store.Trace(traced);
        Ok(value)
    }
}

impl<S: CanvasStore + ?Sized> OffscreenCanvasImpl for OffscreenCanvasBinding<'_, S> {
    /// OffscreenCanvas(width, height) (OffscreenCanvas::Create).
    fn Constructor(&mut self, width: u32, height: u32) -> IDLResult<HostObjectRef> {
        Ok(CreateOffscreenCanvasObject(
            self.store,
            OffscreenCanvas::new(width, height, None),
        ))
    }
    fn width(&self) -> IDLResult<u32> {
        Ok(self.Canvas()?.Width())
    }
    fn setWidth(&mut self, value: u32) -> IDLResult<()> {
        let canvas = self.Canvas()?;
        canvas.SetSize(value, canvas.Height());
        Ok(())
    }
    fn height(&self) -> IDLResult<u32> {
        Ok(self.Canvas()?.Height())
    }
    fn setHeight(&mut self, value: u32) -> IDLResult<()> {
        let canvas = self.Canvas()?;
        canvas.SetSize(canvas.Width(), value);
        Ok(())
    }
    /// OffscreenCanvas::transferToImageBitmap.
    fn transferToImageBitmap(&mut self) -> IDLResult<HostObjectRef> {
        let image = self.Canvas()?.TransferToImageBitmap().map_err(Exception)?;
        let bitmap: Rc<dyn ScriptNativeObject> = Rc::new(ImageBitmapObject(
            canvas::image_bitmap::ImageBitmap::FromImage(image),
        ));
        Ok(HostObjectRef {
            id: self.store.EnsureObject(bitmap),
        })
    }
    /// OffscreenCanvas::convertToBlob: the checks and readback, then
    /// CanvasAsyncBlobCreator's encoding (in the call: the frame is CPU
    /// pixels) resolving the promise with a Blob of the encoded bytes.
    fn convertToBlob(&mut self, options: ImageEncodeOptions) -> IDLResult<HostValue> {
        if !webapi_bindings::bootstrap::CanvasModules::AVAILABLE.encoding || !self.services.modules.encoding {
            return Err(IDLException::NotImplemented);
        }
        const PREFIX: &str = "Failed to execute 'convertToBlob' on 'OffscreenCanvas'";
        let image = match self.Canvas()?.ConvertToBlobImage() {
            Ok(image) => image,
            Err(error) => return RejectPromise(self.store, self.runtime, PREFIX, Exception(error)),
        };
        let mime_type = canvas::canvas_async_blob_creator::ToEncodingMimeType(&options.r#type.ToText());
        let Some((mime_type, bytes)) = self.services.images.as_ref()
            .and_then(|provider| provider.create_encoder())
            .and_then(|encoder| encoder.encode(canvas::canvas_async_blob_creator::EncodingPixels(&image), mime_type, options.quality))
        else {
            // CanvasAsyncBlobCreator::CreateNullAndReturnResult's rejection.
            return RejectPromise(
                self.store,
                self.runtime,
                PREFIX,
                IDLException::DOM("EncodingError", "Encoding of the source image has failed."),
            );
        };
        let blob = self.store.CreateBlob(bytes.into(), mime_type);
        Resolved(self.runtime, blob)
    }
    /// OffscreenCanvasModule::getContext (offscreen_canvas_module.cc).
    fn getContext(
        &mut self,
        contextType: OffscreenRenderingContextType,
        attributes: CanvasContextCreationAttributesModule,
    ) -> IDLResult<HostValue> {
        if self.Canvas()?.IsNeutered() {
            return Err(IDLException::DOM(
                "InvalidStateError",
                "OffscreenCanvas object is detached",
            ));
        }
        let Some(context_type) = CanvasContextType::FromContextId(contextType.AsStr()) else {
            return Ok(HostValue::Null(JavaScriptNull));
        };
        let attributes = canvas::CanvasContextCreationAttributesCore {
            alpha: attributes.alpha,
            desynchronized: attributes.desynchronized,
            desynchronized_specified: attributes.desynchronized,
            ..Default::default()
        };
        self.GetContext(context_type, attributes)
    }
}

/// Run one generated OffscreenCanvas member on wrapper `receiver` (0 for
/// the constructor).
pub(crate) fn Run<S: CanvasStore + ?Sized>(
    store: &S,
    services: &CanvasServices,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
    runtime: &mut dyn JavaScriptHostRuntime,
) -> Option<HostResult> {
    let object = ObjectOf::<OffscreenCanvasObject, S>(store, receiver);
    if operation != IDLOperation::Construct && object.is_none() {
        return None;
    }
    let mut binding = OffscreenCanvasBinding {
        store,
        object,
        services,
        runtime,
    };
    crate::idl::DispatchOffscreenCanvas(&mut binding, operation, member, arguments)
}
