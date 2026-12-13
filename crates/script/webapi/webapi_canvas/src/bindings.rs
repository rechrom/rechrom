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

use dom::dom_mutation::DOMMutation;
use dom::Document;
use javascript::javascript_runtime::{HostResult, HostValue};
use webapi_bindings::idl::{DOMString, FromHostResult, IDLOperation, IDLResult, IntoIDLValue};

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
    /// The context of `request`'s type for canvas `canvas` (node `index` of
    /// `document`): the existing one, a new one, or null.
    fn GetContext(
        &self,
        canvas: u64,
        document: &Document,
        index: usize,
        request: GetContextRequest<'_>,
    ) -> HostResult;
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
    member: &str,
    arguments: &[HostValue],
    factories: &dyn CanvasRenderingContextFactories,
) -> Option<CanvasOperation> {
    if interface != "HTMLCanvasElement" {
        return None;
    }
    let mut binding = CanvasElementBinding::new(document, index, receiver, factories);
    let result = crate::idl::DispatchHTMLCanvasElement(&mut binding, operation, member, arguments)?;
    Some(match binding.pending.take() {
        Some(mutation) => CanvasOperation::Mutate { mutation, result },
        None => CanvasOperation::Done(result),
    })
}
