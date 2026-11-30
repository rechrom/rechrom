//! FontFaceSet (Blink core/css/font_face_set.cc, font_face_set_document.cc):
//! document.fonts.status, moved from the `__fontStatus` arm of
//! `DOMJavaScriptBindings::CallDOMService` in
//! crates/webapi/webapi/src/dom_bindings/services.rs. Loading state comes
//! from the connected resource loader through `doors::ReadFontLoading`.

use std::cell::RefCell;

use dom::persistent_document::DOMNodeType;
use dom::DOM;
use javascript::javascript_runtime::{HostObjectId, HostResult, HostValue};
use webapi_bindings::host_result::{type_error, value};

use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

use crate::bindings::CSSBindingServices;
use crate::doors::ReadFontLoading;
use crate::idl::{FontFaceSetImpl, FontFaceSetLoadStatus};

/// FontFaceSet::status on the receiver Document: "loading" while the
/// loader still has selected-face work, otherwise "loaded".
pub fn Status(
    document_owner: &RefCell<DOM>,
    receiver: HostObjectId,
    arguments: &[HostValue],
    read_font_loading: Option<&mut ReadFontLoading>,
) -> HostResult {
    let is_document = {
        let owner = document_owner.borrow();
        let document = owner.GetDocument();
        document
            .FindNodeById(receiver)
            .is_some_and(|index| document.Node(index).Type() == DOMNodeType::kDocument)
    };
    if !is_document || !arguments.is_empty() {
        return type_error("Illegal invocation");
    }
    value(HostValue::String(
        if IsLoading(read_font_loading) { "loading" } else { "loaded" }.into(),
    ))
}

/// FontFaceSet::status's question: does the connected loader still have
/// selected-face transport or decode work?
pub fn IsLoading(read_font_loading: Option<&mut ReadFontLoading>) -> bool {
    read_font_loading.is_some_and(|read| read())
}

/// FontFaceSet (font_face_set.cc, font_face_set_document.cc) of the
/// Document node `document` behind the generated `FontFaceSetImpl`
/// (idl/font_face_set.idl subset).
pub struct FontFaceSetBinding<'s, 'a> {
    pub services: &'s CSSBindingServices<'a>,
    pub document: usize,
}

impl FontFaceSetImpl for FontFaceSetBinding<'_, '_> {
    // FontFaceSet::load / ready resolve promises the area cannot create;
    // FontFaceSet::check needs the FontFaceCache match. The wrapper keeps
    // its own versions of these for now.
    fn load(&mut self, _font: DOMString, _text: DOMString) -> IDLResult<HostValue> {
        Err(IDLException::NotImplemented)
    }
    fn check(&mut self, _font: DOMString, _text: DOMString) -> IDLResult<bool> {
        Err(IDLException::NotImplemented)
    }
    fn ready(&self) -> IDLResult<HostValue> {
        Err(IDLException::NotImplemented)
    }
    // FontFaceSet::status: "loading" while the loader has selected-face work.
    fn status(&self) -> IDLResult<FontFaceSetLoadStatus> {
        let mut doors = self.services.doors.borrow_mut();
        Ok(if IsLoading(doors.read_font_loading.as_deref_mut()) {
            FontFaceSetLoadStatus::Loading
        } else {
            FontFaceSetLoadStatus::Loaded
        })
    }
}
