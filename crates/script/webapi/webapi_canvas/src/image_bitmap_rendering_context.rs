//! ImageBitmapRenderingContext's script face (Blink modules/canvas/
//! imagebitmap/image_bitmap_rendering_context.idl at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) over the canvas engine's
//! ImageBitmapRenderingContext.
//!
//! The context is a native object of the Window's wrapper store whose
//! identity is the engine context's owner, so getContext('bitmaprenderer')
//! returns the same object; its `canvas` is the HTMLCanvasElement or the
//! OffscreenCanvas it renders into.

use std::any::Any;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use canvas::image_bitmap_rendering_context::{
    ImageBitmapRenderingContext, ImageBitmapRenderingContextFactory,
};
use dom::Document;
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue, JavaScriptNull};
use webapi_bindings::idl::{IDLException, IDLResult};

use crate::canvas_rendering_context_2d::{ContextCanvas, Exception, ObjectOf, Wrap};
use crate::idl::ImageBitmapRenderingContextImpl;
use crate::image_bitmap::ImageBitmapObject;
use crate::offscreen_canvas::OffscreenCanvasObject;
use crate::path_2d::Path2DStore;

/// The interface this module binds.
pub const BITMAP_RENDERER_INTERFACE: &str = "ImageBitmapRenderingContext";

/// The Window store's ImageBitmapRenderingContext.
pub struct ImageBitmapRenderingContextObject {
    pub context: ImageBitmapRenderingContext,
    pub canvas: ContextCanvas,
    /// The canvas element's context owner, kept with the wrapper.
    _owner: Option<Rc<RefCell<canvas::HTMLCanvasElementState>>>,
}

impl ImageBitmapRenderingContextObject {
    /// An OffscreenCanvas's bitmaprenderer context object.
    pub fn Offscreen(context: ImageBitmapRenderingContext, canvas: Weak<OffscreenCanvasObject>) -> Self {
        Self {
            context,
            canvas: ContextCanvas::Offscreen(canvas),
            _owner: None,
        }
    }
}

impl ScriptNativeObject for ImageBitmapRenderingContextObject {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptIdentity(&self) -> usize {
        self.context.ScriptIdentity()
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        BITMAP_RENDERER_INTERFACE
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        self.canvas.Visit(visit);
    }
}

/// HTMLCanvasElement::GetCanvasRenderingContext for "bitmaprenderer" on
/// canvas node `index` of `document` (wrapper id `canvas`): the canvas's
/// bitmaprenderer context (the same wrapper on every call), null when it
/// already has another context family, else a new context from
/// ImageBitmapRenderingContext::Factory. did_draw is the canvas's
/// HTMLCanvasElement::DidDraw (the Page's paint-resource invalidation).
pub fn GetContextBitmapRenderer<S: Path2DStore + ?Sized>(
    store: &S,
    document: &Document,
    index: usize,
    canvas: u64,
    attributes: canvas::CanvasContextCreationAttributesCore,
    did_draw: Option<Rc<dyn Fn()>>,
) -> HostResult {
    let null = || webapi_bindings::host_result::value(HostValue::Null(JavaScriptNull));
    let owner = document.CanvasElementState(index);
    let existing = owner.borrow().ContextType();
    let context = match existing {
        Some(canvas::CanvasContextType::BitmapRenderer) => owner.borrow().BitmapRenderingContext(),
        Some(_) => return null(),
        None => {
            let mut factory = ImageBitmapRenderingContextFactory::default();
            let created = owner
                .borrow_mut()
                .GetCanvasRenderingContext(&mut factory, "bitmaprenderer", attributes)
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
    if let Some(did_draw) = did_draw {
        context.SetDidDraw(did_draw);
    }
    let object: Rc<dyn ScriptNativeObject> = Rc::new(ImageBitmapRenderingContextObject {
        context,
        canvas: ContextCanvas::Element(canvas),
        _owner: Some(owner),
    });
    webapi_bindings::host_result::value(HostValue::Object(Wrap(store, object)))
}

/// The native side of the generated ImageBitmapRenderingContext.
pub struct BitmapRendererBinding<'a, S: Path2DStore + ?Sized> {
    pub store: &'a S,
    pub object: Rc<ImageBitmapRenderingContextObject>,
}

impl<S: Path2DStore + ?Sized> ImageBitmapRenderingContextImpl for BitmapRendererBinding<'_, S> {
    /// ImageBitmapRenderingContext::getHTMLOrOffscreenCanvas.
    fn getHTMLOrOffscreenCanvas(&self) -> IDLResult<HostValue> {
        let id = self
            .object
            .canvas
            .WrapperId(self.store)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))?;
        Ok(HostValue::Object(HostObjectRef { id }))
    }
    /// ImageBitmapRenderingContext::transferFromImageBitmap.
    fn transferFromImageBitmap(&mut self, bitmap: Option<HostObjectRef>) -> IDLResult<()> {
        let bitmap = match bitmap {
            None => None,
            Some(HostObjectRef { id }) => Some(ObjectOf::<ImageBitmapObject, S>(self.store, id).ok_or_else(|| {
                IDLException::TypeError(
                    "Failed to execute 'transferFromImageBitmap' on 'ImageBitmapRenderingContext': parameter 1 is not of type 'ImageBitmap'."
                        .into(),
                )
            })?),
        };
        self.object
            .context
            .transferFromImageBitmap(bitmap.as_ref().map(|bitmap| &bitmap.0))
            .map_err(Exception)
    }
}
