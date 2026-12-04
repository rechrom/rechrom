//! The Window's typed handle to its current Document's bindings
//! (`webapi_window::doors::WindowDocument`; LocalDOMWindow::document()).
//! `WebApiEngine` gives the Window one per Document and replaces it when a
//! reused Window gets its new Document, so the Window's scroll and
//! document.domain members never call the Document's bindings by name.
use super::*;

struct CurrentWindowDocument(Rc<RefCell<DOMJavaScriptBindings>>);

/// The Window's handle to `bindings`' Document.
pub fn WindowDocumentHandle(
    bindings: &Rc<RefCell<DOMJavaScriptBindings>>,
) -> Rc<dyn webapi_window::doors::WindowDocument> {
    Rc::new(CurrentWindowDocument(bindings.clone()))
}

impl webapi_window::doors::WindowDocument for CurrentWindowDocument {
    fn ViewportScrollOffset(&self, axis_x: bool) -> f64 {
        self.0.borrow_mut().ViewportScrollOffset(axis_x)
    }

    fn ScrollViewport(
        &self,
        relative: bool,
        left: Option<f64>,
        top: Option<f64>,
        behavior: &str,
    ) -> Result<(), String> {
        self.0.borrow_mut().ScrollViewport(relative, left, top, behavior)
    }

    // Document::domain (core/dom/document.cc): the security origin's domain.
    fn Domain(&self) -> String {
        let bindings = self.0.borrow();
        let owner = bindings.document.borrow();
        owner.GetDocument().SecurityContext().Origin().Domain()
    }

    // Document::setDomain (core/dom/document.cc) once the Window checked the
    // value: SecurityOrigin::SetDomainFromDOM.
    fn SetDomain(&self, domain: String) {
        let bindings = self.0.borrow();
        let owner = bindings.document.borrow();
        owner.GetDocument().SecurityContext().Origin().SetDomainFromDOM(domain);
    }
}
