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

use crate::doors::ReadFontLoading;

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
    let loading = read_font_loading.is_some_and(|read| read());
    value(HostValue::String(
        if loading { "loading" } else { "loaded" }.into(),
    ))
}
