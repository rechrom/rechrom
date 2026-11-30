//! HTMLDetailsElement (Blink core/html/html_details_element.cc) behind the
//! generated `HTMLDetailsElementImpl` (idl/html_details_element.idl).
//!
//! `open` and `name` are `[CEReactions, Reflect]`: bind_gen's reflected
//! accessors read and write the content attributes, and
//! HTMLDetailsElement::ParseAttribute (html_details_element.cc, on the DOM
//! owner) runs the toggle event and the name-group exclusivity when `open`
//! changes.

use webapi_bindings::idl::{HostObjectRef, IDLException, IDLResult};

use crate::bindings::{reflect_boolean, reflect_string, HTMLElementBinding};
use crate::idl::HTMLDetailsElementImpl;

impl HTMLDetailsElementImpl for HTMLElementBinding<'_> {
    // [HTMLConstructor]: the bootstrap's constructHTMLElement.
    fn Constructor(&mut self) -> IDLResult<HostObjectRef> {
        Err(IDLException::NotImplemented)
    }

    reflect_boolean! {
        open / setOpen = "open",
    }
    reflect_string! {
        name / setName = "name",
    }
}
