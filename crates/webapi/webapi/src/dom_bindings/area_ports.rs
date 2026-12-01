//! The ports the facade implements for the areas' generated members that
//! reach outside their area (crates/webapi/README.md, store traits): the
//! DOM area's `NodeBindingHost` (the Page's focus door and the paint_skia
//! path value service, which no area may name), the canvas area's
//! `CanvasRenderingContextFactories` (the webgl area's context table) and
//! the Page's pointer capture door a generated Element member defers to.
use super::*;

impl webapi_dom::bindings::NodeBindingHost for DOMJavaScriptBindings {
    /// Document::hasFocus (core/dom/document.cc): the Page's
    /// FocusController state for the document's frame.
    fn DocumentHasFocus(&self, document: &dom::Document) -> bool {
        self.services
            .host
            .read_document_focus
            .as_ref()
            .and_then(|read| read(document.RootHandle().Identity()))
            .is_some_and(|focus| focus.has_focus)
    }

    /// SVGGeometryElement::getTotalLength (core/svg/svg_geometry_element.cc)
    /// -> Path::length() (platform/geometry/path.cc): the platform path
    /// value service lives in the paint_skia value root.
    fn PathLength(&self, path: &dom::svg_path_parser::ParsedSVGPath) -> Option<f32> {
        paint_skia::path::PathLength(&path.commands)
    }
}

impl webapi_canvas::bindings::CanvasRenderingContextFactories for DOMJavaScriptBindings {
    /// html_canvas_element.cc GetCanvasRenderingContext: the WebGL context
    /// factory modules/webgl registers is the webgl area's context table.
    fn GetContext(
        &self,
        canvas: HostObjectId,
        document: &dom::Document,
        index: usize,
        request: webapi_canvas::html_canvas_element::GetContextRequest<'_>,
    ) -> HostResult {
        self.webgl_contexts.GetContext(
            canvas,
            || document.CanvasElementState(index),
            request.context_id,
            request.context_type,
            request.attributes,
        )
    }
}

impl DOMJavaScriptBindings {
    /// Element::setPointerCapture / releasePointerCapture /
    /// hasPointerCapture (core/dom/element.cc:10091-10131) through the
    /// Page's pointer capture door (PointerEventManager), run once the
    /// document borrow is released. Without a door nothing is captured.
    pub(super) fn RunPointerCapture(
        &self,
        operation: PointerCaptureOperation,
        pointer_id: i32,
        element: HostObjectId,
    ) -> HostResult {
        let Some(handler) = self.pointer_capture.clone() else {
            return if operation == PointerCaptureOperation::Has {
                Self::value(HostValue::Boolean(false))
            } else {
                HostResult::default()
            };
        };
        match handler(operation, pointer_id, element) {
            Ok(value) => Self::value(HostValue::Boolean(value)),
            Err(error) => {
                let (name, message) = match error {
                    interaction::PointerCaptureError::NoActivePointer => (
                        "NotFoundError",
                        "No active pointer with the given id is found.",
                    ),
                    interaction::PointerCaptureError::InvalidState => {
                        ("InvalidStateError", "InvalidStateError")
                    }
                };
                webapi_bindings::dom_exception::DOMExceptionRecord(name, message)
            }
        }
    }
}
