//! Doors: the only backward edges from the HTML area to the Page. Each is a
//! narrow callback the Page installs on the facade's `DOMBindingsHost` /
//! `DOMJavaScriptBindings` (crates/script/webapi/webapi/src/dom_bindings/doors.rs);
//! nothing else in this package reaches Page, the focus controller, the
//! form submission scheduler or the document's CloseWatcher stack.
//!
//! Each callback is copied out of the bindings and runs only after the
//! host/window/DOM borrows are released (webapi/dom_bindings.cc:818-821).

use std::rc::Rc;

use dom_values::popup_types::CloseWatcherId;
use interaction::close_watcher::NativeCloseWatcher;
use interaction::events::EventTarget;
use interaction::fileapi::{
    FormDataConstructionError, FormDataObject,
};
use javascript::javascript_runtime::{HostObjectId, JavaScriptHostRuntime};

/// Element::innerText (core/editing/element_inner_text.cc:502-513): the
/// Page's ElementInnerTextCollector over the resident layout tree for the
/// element; `None` when the element is unknown.
pub type ReadInnerText = Box<dyn FnMut(dom::Element) -> Option<Vec<u16>>>;

/// HTMLElement::unclosedOffsetParent (core/html/html_element.cc:4378-4387):
/// the Page runs UpdateStyleAndLayoutForNode, then answers the node id of
/// the element's LayoutObject::OffsetParent(this); `None` for null.
pub type ReadOffsetParent = Box<dyn FnMut(dom::Element) -> Option<u64>>;

/// FormData::Create(HTMLFormElement*, HTMLElement* submitter)
/// (core/html/forms/form_data.cc): the Page constructs the entry list
/// through the form's submission owner.
pub type FormDataConstructor = Rc<
    dyn Fn(
        HostObjectId,
        Option<HostObjectId>,
        &mut dyn JavaScriptHostRuntime,
    ) -> Result<Rc<FormDataObject>, FormDataConstructionError>,
>;

/// Native CloseWatcher operations are routed to Interaction's canonical
/// document stack; only the invocation borrows the current JavaScript runtime.
#[derive(Clone)]
pub struct CloseWatcherHost {
    pub create:
        Rc<dyn Fn(u64, Rc<EventTarget>, bool) -> Result<Rc<NativeCloseWatcher>, String>>,
    pub invoke:
        Rc<dyn Fn(CloseWatcherId, bool, &mut dyn JavaScriptHostRuntime) -> Result<(), String>>,
    pub destroy: Rc<dyn Fn(CloseWatcherId)>,
}
