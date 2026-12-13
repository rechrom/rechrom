//! HTMLDialogElement (Blink core/html/html_dialog_element.cc) behind the
//! generated `HTMLDialogElementImpl` (idl/html_dialog_element.idl).
//!
//! `open` is `[CEReactions, Reflect] attribute boolean open`: bind_gen's
//! reflected accessors read and write the `open` content attribute, and
//! HTMLDialogElement::ParseAttribute (on the DOM owner) reacts to it.
//! showModal / close build the mutation of `dialog` (the top-layer
//! algorithms run on the DOM owner when the facade emits it).

use webapi_bindings::idl::{DOMString, HostValue, IDLException, IDLResult};

use crate::bindings::{reflect_boolean, HTMLElementBinding};
use crate::idl::HTMLDialogElementImpl;

impl HTMLElementBinding<'_> {
    fn DialogMutation(&self, member: &str, arguments: &[HostValue]) -> IDLResult<()> {
        match crate::dialog::DialogOrPopoverMutation(self.Node(), self.receiver, member, arguments)
        {
            Ok(mutation) => self.MutatePopup(mutation),
            // Unreachable for a dialog receiver (`Implements` checked it);
            // decline rather than raise from close(), which has no
            // [RaisesException].
            Err(_) => Err(IDLException::NotImplemented),
        }
    }
}

impl HTMLDialogElementImpl for HTMLElementBinding<'_> {
    reflect_boolean! {
        open / setOpen = "open",
    }

    // cpp: html_dialog_element.h returnValue() / setReturnValue(): the
    // dialog's return_value_ (initially "", html_dialog_element.cc:142),
    // which close(returnValue) replaces (html_dialog_element.cc:194-196).
    fn returnValue(&self) -> IDLResult<DOMString> {
        let units = self
            .document
            .PopupLifecycleState()
            .dialogs
            .get(&self.receiver)
            .map(|data| data.return_value.clone())
            .unwrap_or_default();
        Ok(DOMString::Units(units.into()))
    }
    fn setReturnValue(&mut self, value: DOMString) -> IDLResult<()> {
        let units: std::rc::Rc<[u16]> = match value {
            DOMString::Units(units) => units,
            DOMString::Text(text) => text.encode_utf16().collect::<Vec<_>>().into(),
        };
        self.Mutate(dom::dom_mutation::DOMMutation {
            mutation_type: dom::dom_mutation::DOMMutationType::kSetDialogReturnValue,
            target_node_id: self.receiver,
            utf16_value: Some(units),
            ..Default::default()
        })
    }

    // cpp: html_dialog_element.cc:552-616 showModal.
    fn showModal(&mut self) -> IDLResult<()> {
        self.DialogMutation("showModal", &[])
    }

    // cpp: html_dialog_element.cc:148-224 close(returnValue).
    fn close(&mut self, return_value: Option<DOMString>) -> IDLResult<()> {
        let arguments: Vec<HostValue> = return_value
            .into_iter()
            .map(|value| match value {
                DOMString::Units(units) => HostValue::String16(units),
                DOMString::Text(text) => HostValue::String(text),
            })
            .collect();
        self.DialogMutation("close", &arguments)
    }
}
