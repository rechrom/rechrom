//! Native Range wrapper and DOMSelection projection.
//!
//! Chromium: core/dom/range.{h,cc}; core/editing/dom_selection.{h,cc}.
//! The Range operations live in `webapi_dom::range`; this facade module
//! keeps the wrapper (interaction's ScriptNativeObject) and the Selection
//! host over Interaction's FrameSelection.
//! DOM retains live Range boundaries and Interaction retains FrameSelection.
//! JavaScript wrappers carry neither a copied range nor a copied selection.

use super::*;
use interaction::dispatch::bindings::script_invocation::ScriptNativeObject;
use std::any::Any;

struct NativeRange(dom::DOMRangeHandle);

impl ScriptNativeObject for NativeRange {
    fn AsAny(&self) -> &dyn Any {
        self
    }

    fn ScriptInterfaceName(&self) -> &'static str {
        "Range"
    }
}

impl DOMJavaScriptBindings {
    fn RangeError(error: dom::DOMRangeError) -> HostResult {
        webapi_dom::dom_exception::ThrowRangeError(error)
    }

    fn NativeRange(&self, id: HostObjectId) -> Option<Rc<NativeRange>> {
        self.native_abort
            .NativeFromValue(&HostValue::Object(HostObjectRef { id }))
    }

    fn NewNativeRangeValue(
        &self,
        start: dom::DOMBoundaryPoint,
        end: dom::DOMBoundaryPoint,
    ) -> Result<HostValue, dom::DOMRangeError> {
        let range = self
            .document
            .borrow_mut()
            .GetDocumentMut()
            .CreateRange(start, end)?;
        let native: Rc<dyn ScriptNativeObject> = Rc::new(NativeRange(range));
        let id = self.native_abort.EnsureObject(native);
        Ok(self.native_abort.NativeValue(id))
    }

    fn RangeCall(
        &self,
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        if member == "__rangeCreate" {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            if document.Node(document.Root()).Id() != receiver {
                return Some(Self::type_error("Illegal Document invocation"));
            }
            let point = dom::DOMBoundaryPoint {
                node_id: receiver,
                offset: 0,
            };
            drop(owner);
            return Some(match self.NewNativeRangeValue(point, point) {
                Ok(value) => Self::value(value),
                Err(error) => Self::RangeError(error),
            });
        }
        let range = self.NativeRange(receiver)?;
        let mut owner = self.document.borrow_mut();
        webapi_dom::range::CallRange(owner.GetDocumentMut(), &range.0, member, arguments)
    }

    /// Range::cloneRange (range.cc): a new live range with this range's
    /// boundary points. `None` when `receiver` is not a Range.
    pub(super) fn CloneRange(&self, receiver: HostObjectId) -> Option<HostResult> {
        let range = self.NativeRange(receiver)?;
        let boundaries = self.document.borrow().GetDocument().Range(&range.0);
        let Some(boundaries) = boundaries else {
            return Some(Self::RangeError(dom::DOMRangeError::WrongDocument));
        };
        Some(match self.NewNativeRangeValue(boundaries.start, boundaries.end) {
            Ok(value) => Self::value(value),
            Err(error) => Self::RangeError(error),
        })
    }

    pub(super) fn IsNativeRange(&self, id: HostObjectId) -> bool {
        self.NativeRange(id).is_some()
    }

    /// A member of the generated Range / NodeRange / AbstractRange
    /// interfaces (webapi_dom `range_binding`) on Range wrapper `receiver`.
    /// `None` when `receiver` is not a Range or the member is not bound.
    pub(super) fn DispatchGeneratedRange(
        &self,
        receiver: HostObjectId,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        let range = self.NativeRange(receiver)?;
        let ranges = |id: u64| self.NativeRange(id).map(|range| range.0.clone());
        let mut owner = self.document.borrow_mut();
        webapi_dom::bindings::DispatchRange(
            owner.GetDocumentMut(),
            &range.0,
            &ranges,
            operation,
            member,
            arguments,
        )
    }

    /// Document::createRange and the Range constructor ([CallWith=Document]):
    /// a new live range collapsed at (document, 0).
    pub(super) fn CreateRange(&self, document_id: HostObjectId) -> HostResult {
        self.RangeCall(document_id, "__rangeCreate", &[])
            .unwrap_or_else(|| Self::type_error("Illegal Document invocation"))
    }

    /// Window.getSelection's host member: the document's one Selection.
    fn SelectionCall(&self, member: &str) -> Option<HostResult> {
        (member == "__selectionObject").then(|| self.DocumentSelection())
    }

    /// DomSelection::CreateRange: a new live Range wrapper.
    fn NewNativeRangeRef(
        &self,
        range: dom::DOMStaticRange,
    ) -> Result<HostObjectRef, dom::DOMRangeError> {
        let range = self
            .document
            .borrow_mut()
            .GetDocumentMut()
            .CreateRange(range.start, range.end)?;
        let native: Rc<dyn ScriptNativeObject> = Rc::new(NativeRange(range));
        Ok(HostObjectRef {
            id: self.native_abort.EnsureObject(native),
        })
    }

    pub(super) fn PrepareRangeSelection(
        &self,
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostContinuation> {
        let result = self
            .RangeCall(receiver, member, arguments)
            .or_else(|| self.SelectionCall(member))?;
        Some(Box::new(move |_| result))
    }
}

/// The frame's selection owner (the Page's DOMSelectionHost) and this
/// store's Range wrappers, lent to the generated Selection
/// (`webapi_dom::selection_binding`).
pub(super) struct SelectionHostAdapter<'a> {
    pub(super) bindings: &'a DOMJavaScriptBindings,
    pub(super) host: DOMSelectionHost,
}

impl webapi_dom::selection_binding::SelectionHost for SelectionHostAdapter<'_> {
    fn Read(&self) -> Option<webapi_dom::selection_binding::SelectionPoints> {
        (self.host.read)().map(|selection| webapi_dom::selection_binding::SelectionPoints {
            anchor: selection.anchor,
            focus: selection.focus,
        })
    }
    fn Write(&self, selection: Option<webapi_dom::selection_binding::SelectionPoints>) {
        // The FrameSelection write keeps the anchor / focus order.
        (self.host.write)(selection.map(|selection| dom::DOMStaticRange {
            start: selection.anchor,
            end: selection.focus,
        }));
    }
    fn Text(&self) -> Vec<u16> {
        (self.host.text)()
    }
    fn NewRange(
        &self,
        range: dom::DOMStaticRange,
    ) -> webapi_bindings::idl::IDLResult<HostObjectRef> {
        self.bindings
            .NewNativeRangeRef(range)
            .map_err(webapi_dom::range_binding::Exception)
    }
    fn LiveRange(&self, id: u64) -> Option<dom::DOMRangeHandle> {
        self.bindings.NativeRange(id).map(|range| range.0.clone())
    }
}
