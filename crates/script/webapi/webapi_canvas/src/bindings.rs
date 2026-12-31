//! The generated HTMLCanvasElement interface of this area (`idl`): its
//! registration entry, the receiver brand check (Blink's WrapperTypeInfo
//! check of the generated callbacks) and its native implementation. The
//! facade registers `INTERFACES` and, for a member HTMLCanvasElement
//! declares on a node that implements it, calls `Dispatch`.
//!
//! [`CanvasElementBinding`] implements the generated
//! `HTMLCanvasElementImpl`: width / height reflection
//! (html_canvas_element.cc). The binding reads the live document under the
//! facade's read borrow; a setter records the content-attribute
//! `DOMMutation`, which `Dispatch` returns as [`CanvasOperation::Mutate`]
//! for the facade to emit once that borrow is released.
//!
//! getContext() (html_canvas_element.cc GetCanvasRenderingContext): the
//! binding converts the request with `html_canvas_element::ParseGetContext`
//! and hands it to the facade's [`CanvasRenderingContextFactories`] port,
//! which creates the webgl area's contexts.

use std::rc::Rc;

use canvas::canvas_async_blob_creator::{EncodingPixels, ToEncodingMimeType};
use canvas::canvas_pattern::Canvas2DImage;
use dom::dom_mutation::DOMMutation;
use dom::Document;
use javascript::javascript_runtime::{HostResult, HostValue, JavaScriptFunction};
use webapi_bindings::idl::{DOMString, FromHostResult, IDLException, IDLOperation, IDLResult, IntoIDLValue};

use crate::html_canvas_element::{
    CanvasDimensionValue, CanvasSetDimensionMutation, CanvasStoredDimension, GetContextRequest,
    ParseGetContext, DEFAULT_CANVAS_HEIGHT, DEFAULT_CANVAS_WIDTH,
};
use crate::idl::{CanvasContextCreationAttributesModule, HTMLCanvasElementImpl};

pub use crate::idl::{BOOTSTRAP_SOURCE, INTERFACES};

/// What the facade does with a dispatched member once it has released the
/// document borrow.
pub enum CanvasOperation {
    /// No deferred work: return this result.
    Done(HostResult),
    /// Emit `mutation` (the width / height content attribute), then return
    /// `result`.
    Mutate {
        mutation: DOMMutation,
        result: HostResult,
    },
}

/// The rendering context factories HTMLCanvasElement reaches
/// (html_canvas_element.cc GetCanvasRenderingContext ->
/// GetRenderingContextFactory: the factories modules register). The facade
/// implements it over the webgl area's context table, which this area may
/// not name.
pub trait CanvasRenderingContextFactories {
    fn Encoder(&self) -> Option<Rc<dyn crate::ImageEncoder>>;
    fn DataURL(&self, bytes: &[u8], mime: &str) -> String;
    fn PostBlob(&self, callback: JavaScriptFunction, export: CanvasExport);
    /// The context of `request`'s type for canvas `canvas` (node `index` of
    /// `document`): the existing one, a new one, or null.
    fn GetContext(
        &self,
        canvas: u64,
        document: &Document,
        index: usize,
        request: GetContextRequest<'_>,
    ) -> HostResult;
    /// HTMLCanvasElementModule::transferControlToOffscreen for canvas
    /// `canvas` (node `index` of `document`): the new OffscreenCanvas
    /// object of the Window's store (`offscreen_canvas::
    /// TransferControlToOffscreen` over the facade's store).
    fn TransferControlToOffscreen(
        &self,
        canvas: u64,
        document: &Document,
        index: usize,
    ) -> IDLResult<javascript::javascript_runtime::HostObjectRef>;
}

/// The immutable frame is captured at the call, even for an asynchronous
/// toBlob task. Subsequent changes to the element cannot affect the result.
pub struct CanvasExport {
    frame: Option<Canvas2DImage>,
    mime: &'static str,
    quality: f64,
    encoder: Option<Rc<dyn crate::ImageEncoder>>,
}

impl CanvasExport {
    pub fn Encode(self) -> Option<(&'static str, Vec<u8>)> {
        self.encoder?.encode(EncodingPixels(&self.frame?), self.mime, self.quality)
    }
}

/// The native side of the generated HTMLCanvasElement for one receiver.
pub struct CanvasElementBinding<'a> {
    document: &'a Document,
    index: usize,
    receiver: u64,
    factories: &'a dyn CanvasRenderingContextFactories,
    /// The setter's content-attribute mutation, recorded only on success.
    pending: Option<DOMMutation>,
}

impl<'a> CanvasElementBinding<'a> {
    /// `index` is the receiver's node (wrapper id `receiver`); `Implements`
    /// has checked its interface.
    pub fn new(
        document: &'a Document,
        index: usize,
        receiver: u64,
        factories: &'a dyn CanvasRenderingContextFactories,
    ) -> Self {
        Self {
            document,
            index,
            receiver,
            factories,
            pending: None,
        }
    }

    // html_canvas_element.cc:1330-1347, 1380-1457. The quality argument
    // is "any": only JS numbers count, without calling valueOf().
    fn Export(&self, mime: DOMString, quality: Option<HostValue>) -> IDLResult<CanvasExport> {
        if !webapi_bindings::bootstrap::CanvasModules::AVAILABLE.encoding {
            return Err(IDLException::NotImplemented);
        }
        let owner = self.document.CanvasElementState(self.index);
        let mut canvas = owner.borrow_mut();
        let tainted = IDLException::DOM("SecurityError", "Tainted canvases may not be exported.");
        if !canvas.OriginClean() {
            return Err(tainted);
        }
        let frame = canvas.SnapshotForEncoding();
        if frame.as_ref().is_some_and(|image| !image.origin_clean) {
            return Err(tainted);
        }
        Ok(CanvasExport {
            frame,
            mime: ToEncodingMimeType(&mime.ToText()),
            quality: match quality {
                Some(HostValue::Number(number)) => number,
                _ => f64::NAN,
            },
            encoder: self.factories.Encoder(),
        })
    }

    /// HTMLCanvasElement::width() / height() (html_canvas_element.h
    /// Size(), kept in sync with the content attribute by ParseAttribute):
    /// the parsed content attribute, or the default.
    fn Dimension(&self, name: &str, default: u32) -> u32 {
        CanvasDimensionValue(
            self.document
                .Node(self.index)
                .FindAttribute(name)
                .map(|attribute| attribute.value.as_str()),
            default,
        )
    }

    /// HTMLCanvasElement::setWidth / setHeight
    /// (html_canvas_element.cc): Element::SetUnsignedIntegralAttribute
    /// with the canvas default.
    fn SetDimension(&mut self, name: &str, default: u32, value: u32) -> IDLResult<()> {
        // html_canvas_element.cc setWidth / setHeight: a placeholder canvas
        // (its control moved to an OffscreenCanvas) is not resizable.
        if self
            .document
            .ExistingCanvasElementState(self.index)
            .is_some_and(|owner| owner.borrow().IsPlaceholder())
        {
            return Err(webapi_bindings::idl::IDLException::DOM(
                "InvalidStateError",
                "Cannot resize canvas after call to transferControlToOffscreen().",
            ));
        }
        let stored = CanvasStoredDimension(value, default);
        self.pending = Some(CanvasSetDimensionMutation(self.receiver, name, stored));
        Ok(())
    }
}

impl HTMLCanvasElementImpl for CanvasElementBinding<'_> {
    fn width(&self) -> IDLResult<u32> {
        Ok(self.Dimension("width", DEFAULT_CANVAS_WIDTH))
    }

    fn setWidth(&mut self, value: u32) -> IDLResult<()> {
        self.SetDimension("width", DEFAULT_CANVAS_WIDTH, value)
    }

    fn height(&self) -> IDLResult<u32> {
        Ok(self.Dimension("height", DEFAULT_CANVAS_HEIGHT))
    }

    fn setHeight(&mut self, value: u32) -> IDLResult<()> {
        self.SetDimension("height", DEFAULT_CANVAS_HEIGHT, value)
    }

    // HTMLCanvasElement::GetCanvasRenderingContext (html_canvas_element.cc):
    // the context type of `contextId`, then the registered factory's
    // context (`ParseGetContext` answers null for the types without a
    // script binding).
    fn getContext(
        &mut self,
        contextId: DOMString,
        attributes: CanvasContextCreationAttributesModule,
    ) -> IDLResult<HostValue> {
        // html_canvas_element_module.cc getContext: a canvas whose control
        // moved to an OffscreenCanvas has no context of its own.
        if self
            .document
            .ExistingCanvasElementState(self.index)
            .is_some_and(|owner| owner.borrow().IsPlaceholder())
        {
            return Err(webapi_bindings::idl::IDLException::DOM(
                "InvalidStateError",
                "Cannot get context from a canvas that has transferred its control to offscreen.",
            ));
        }
        let arguments = [
            IntoIDLValue::IntoIDLValue(contextId),
            HostValue::Boolean(attributes.desynchronized),
            HostValue::Boolean(attributes.alpha),
        ];
        let result = match ParseGetContext(&arguments) {
            Ok(request) => {
                self.factories.GetContext(self.receiver, self.document, self.index, request)
            }
            Err(result) => result,
        };
        FromHostResult(result)
    }

    fn toDataURL(&mut self, mime: DOMString, quality: Option<HostValue>) -> IDLResult<DOMString> {
        let data = self.Export(mime, quality)?.Encode();
        Ok(DOMString::Text(match data {
            Some((mime, bytes)) => self.factories.DataURL(&bytes, mime),
            None => "data:,".into(),
        }))
    }

    fn toBlob(&mut self, callback: JavaScriptFunction, mime: DOMString, quality: Option<HostValue>) -> IDLResult<()> {
        self.factories.PostBlob(callback, self.Export(mime, quality)?);
        Ok(())
    }

    /// HTMLCanvasElementModule::transferControlToOffscreen
    /// (html_canvas_element_module.cc): the facade's port creates the
    /// OffscreenCanvas in the Window's store.
    fn transferControlToOffscreen(&mut self) -> IDLResult<javascript::javascript_runtime::HostObjectRef> {
        self.factories
            .TransferControlToOffscreen(self.receiver, self.document, self.index)
    }
}

/// Whether node `index` implements the generated interface `interface`.
pub fn Implements(interface: &str, document: &Document, index: usize) -> bool {
    interface == "HTMLCanvasElement" && document.Node(index).IsHTMLElement("canvas")
}

/// Dispatch `member` of the generated interface `interface` on node `index`
/// (wrapper id `receiver`), which implements it. `None` when the interface
/// binds no such member natively. `factories` is the facade's context
/// factory port.
pub fn Dispatch(
    interface: &str,
    document: &Document,
    index: usize,
    receiver: u64,
    operation: IDLOperation,
    member: webapi_bindings::idl::IDLDispatchKey<'_>,
    arguments: &[HostValue],
    factories: &dyn CanvasRenderingContextFactories,
) -> Option<CanvasOperation> {
    if interface != "HTMLCanvasElement" {
        return None;
    }
    let mut binding = CanvasElementBinding::new(document, index, receiver, factories);
    let result = crate::idl::DispatchHTMLCanvasElementAt(&mut binding, operation, member, arguments)?;
    Some(match binding.pending.take() {
        Some(mutation) => CanvasOperation::Mutate { mutation, result },
        None => CanvasOperation::Done(result),
    })
}
