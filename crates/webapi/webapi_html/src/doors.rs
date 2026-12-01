//! Doors: the only backward edges from the HTML area to the Page. Each is a
//! narrow callback the Page installs on the facade's `DOMBindingsHost` /
//! `DOMJavaScriptBindings` (crates/webapi/webapi/src/dom_bindings/services.rs);
//! nothing else in this package reaches Page, the focus controller, the
//! form submission scheduler or the document's CloseWatcher stack.
//!
//! Each callback is copied out of the bindings and runs only after the
//! host/window/DOM borrows are released (webapi/dom_bindings.cc:818-821).

use std::rc::Rc;

use foundation::popup_types::CloseWatcherId;
use interaction::default::core::html::closewatcher::close_watcher::NativeCloseWatcher;
use interaction::default_actions_unit::form_validation::ValidationRequired;
use interaction::dispatch::core::dom::events::event_target::EventTarget;
use interaction::dispatch::core::fileapi::form_data_object::{
    FormDataConstructionError, FormDataObject,
};
use javascript::javascript_runtime::{HostObjectId, JavaScriptHostRuntime};

/// HTMLElement::focus / blur (core/html/html_element.cc,
/// core/dom/element.cc Element::focus): the Page's FocusController moves
/// focus to (`true`) or away from (`false`) the element.
// Scoped ownership adapter for source DOMBindingsHost::change_focus.
pub type FocusChangeHandler = Rc<dyn Fn(HostObjectId, bool, &mut dyn JavaScriptHostRuntime)>;

/// HTMLElement::click (core/html/html_element.cc:3689-3695):
/// DispatchSimulatedClick(nullptr, kFromScript) through the Page's
/// Interaction event dispatcher, its listeners run in the runtime.
pub type SimulatedClickHandler = Rc<dyn Fn(HostObjectId, &mut dyn JavaScriptHostRuntime)>;

/// Element::innerText (core/editing/element_inner_text.cc:502-513): the
/// Page's ElementInnerTextCollector over the resident layout tree for the
/// element; `None` when the element is unknown.
pub type ReadInnerText = Box<dyn FnMut(HostObjectId) -> Option<Vec<u16>>>;

/// ListedElement::checkValidity / reportValidity and
/// HTMLFormElement::checkValidity / reportValidity
/// (core/html/forms/listed_element.cc, html_form_element.cc): `true` to
/// report (interactive validation).
// Rust ownership adapter for the callbacks in DOMBindingsHost.
// Page must supply real resolution and measurement; absent callbacks retain the
// source's default behavior and do not imply that a Page has been implemented.
pub type FormValidationHandler = Rc<
    dyn Fn(HostObjectId, bool, &mut dyn JavaScriptHostRuntime) -> Result<bool, ValidationRequired>,
>;

/// HTMLFormElement::submit / requestSubmit (html_form_element.cc): form,
/// optional submitter, and whether the submit event is dispatched
/// (`requestSubmit`).
pub type SubmitFormHandler =
    Rc<dyn Fn(HostObjectId, Option<HostObjectId>, bool, &mut dyn JavaScriptHostRuntime)>;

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
