//! The generated interfaces of this area (`idl`): their registration
//! entries, the receiver brand checks (Blink's WrapperTypeInfo check of the
//! generated callbacks) and the selection of each interface's native
//! implementation. The facade registers `INTERFACES` and, for a member a
//! registered interface declares, calls `Dispatch` with the declaring
//! interface the receiver implements.
//!
//! One binding type, [`HTMLElementBinding`], implements every generated
//! `<Name>Impl` trait of the area; the per-interface modules
//! (`input_element`, `option_element`, `select_element`, `dialog_element`,
//! `details_element`, `image_element`) hold those impls. The binding reads
//! the live document under the facade's read borrow. Work that must run
//! after that borrow is released is recorded as one pending operation and
//! returned as an [`HTMLOperation`]:
//!
//! - a `DOMMutation` (a setter or method of Blink core/html that mutates the
//!   element), which the facade emits;
//! - a constraint-validation read or `setCustomValidity`
//!   (`form_validation::CallFormValidation`, which borrows the DOM owner
//!   mutably);
//! - `checkValidity()` / `reportValidity()`, which run the facade's
//!   `FormValidationHandler` door continuation.
//!
//! A member whose native code is not in this area yet answers
//! `IDLException::NotImplemented`; `Dispatch` then returns `None` so the
//! caller keeps its hand-written path for it.

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom::persistent_document::DOMNode;
use dom::Document;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue};
use webapi_bindings::idl::{DOMString, IDLOperation, IDLResult};

pub use crate::idl::INTERFACES;

/// What the facade does with a dispatched member once it has released the
/// document borrow.
pub enum HTMLOperation {
    /// No deferred work: return this result.
    Done(HostResult),
    /// Emit `mutation`, then return `result`.
    Mutate {
        mutation: DOMMutation,
        result: HostResult,
        /// The mutation runs a dialog / popover algorithm whose
        /// DOMException the facade maps to script
        /// (`DOMJavaScriptBindings::popup_error`).
        popup_exceptions: bool,
    },
    /// ListedElement validity reads and `setCustomValidity`: the result of
    /// `form_validation::CallFormValidation(document, state, emit,
    /// receiver, member, &arguments)`.
    FormValidation {
        member: &'static str,
        arguments: Vec<HostValue>,
    },
    /// ListedElement::checkValidity (`report == false`) /
    /// reportValidity (`report == true`): the facade's
    /// `FormValidationHandler` door continuation, whose boolean is the
    /// result.
    CheckValidity { report: bool },
}

/// Work a trait method recorded for after the document borrow.
pub(crate) enum Pending {
    Mutation {
        mutation: DOMMutation,
        popup_exceptions: bool,
    },
    FormValidation {
        member: &'static str,
        arguments: Vec<HostValue>,
    },
    CheckValidity {
        report: bool,
    },
}

/// The native side of every generated HTML interface for one receiver.
pub struct HTMLElementBinding<'a> {
    pub(crate) document: &'a Document,
    pub(crate) index: usize,
    pub(crate) receiver: u64,
    /// Set only on a successful path: an implementation that raises
    /// returns its exception before recording anything. A cell because
    /// generated getters take `&self` and the validity getters defer too.
    pub(crate) pending: std::cell::Cell<Option<Pending>>,
}

impl<'a> HTMLElementBinding<'a> {
    /// `index` is the receiver's node (wrapper id `receiver`); `Implements`
    /// has checked its interface.
    pub fn new(document: &'a Document, index: usize, receiver: u64) -> Self {
        Self {
            document,
            index,
            receiver,
            pending: std::cell::Cell::new(None),
        }
    }

    pub(crate) fn Node(&self) -> &'a DOMNode {
        self.document.Node(self.index)
    }

    pub(crate) fn NodeReference(&self, node: usize) -> HostObjectRef {
        HostObjectRef {
            id: self.document.Node(node).Id(),
        }
    }

    fn Record(&self, pending: Pending) {
        let previous = self.pending.replace(Some(pending));
        debug_assert!(previous.is_none(), "one member recorded two operations");
    }

    /// Record `mutation` for the facade to emit.
    pub(crate) fn Mutate(&self, mutation: DOMMutation) -> IDLResult<()> {
        self.Record(Pending::Mutation {
            mutation,
            popup_exceptions: false,
        });
        Ok(())
    }

    /// Record a dialog / popover `mutation`, whose DOMException the facade
    /// maps to script.
    pub(crate) fn MutatePopup(&self, mutation: DOMMutation) -> IDLResult<()> {
        self.Record(Pending::Mutation {
            mutation,
            popup_exceptions: true,
        });
        Ok(())
    }

    /// The validity work is not answered here: `Dispatch` returns it as
    /// `HTMLOperation::FormValidation` / `CheckValidity`.
    pub(crate) fn Defer<T>(&self, pending: Pending) -> IDLResult<T> {
        self.Record(pending);
        Err(webapi_bindings::idl::IDLException::NotImplemented)
    }

    /// ListedElement validity read `property` (willValidate,
    /// validationMessage), answered by `CallFormValidation`.
    pub(crate) fn DeferValidityRead<T>(&self, property: &str) -> IDLResult<T> {
        self.Defer(Pending::FormValidation {
            member: "__controlValidity",
            arguments: vec![HostValue::String(property.into())],
        })
    }

    /// ListedElement::setCustomValidity (listed_element.cc).
    pub(crate) fn DeferSetCustomValidity(&self, error: DOMString) -> IDLResult<()> {
        let message = match error {
            DOMString::Units(units) => HostValue::String16(units),
            DOMString::Text(text) => HostValue::String(text),
        };
        self.Defer(Pending::FormValidation {
            member: "setCustomValidity",
            arguments: vec![message],
        })
    }

    // Reflected content attributes (Blink bind_gen's [Reflect] getters and
    // setters: Element::FastHasAttribute / FastGetAttribute /
    // SetBooleanAttribute / setAttribute). `name` is the lowercase content
    // attribute name in no namespace.

    pub(crate) fn ReflectBoolean(&self, name: &str) -> IDLResult<bool> {
        Ok(self.Node().AttributeValueUTF16(name).is_some())
    }

    // cpp: third_party/blink/renderer/core/dom/element.cc
    // Element::SetBooleanAttribute: setAttribute(name, g_empty_atom) when
    // true, removeAttribute(name) when false (a no-op for a missing
    // attribute).
    pub(crate) fn SetReflectBoolean(&self, name: &str, value: bool) -> IDLResult<()> {
        if value {
            return self.SetAttribute(name, DOMString::default());
        }
        if self.Node().AttributeValueUTF16(name).is_none() {
            return Ok(());
        }
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kRemoveAttribute,
            target_node_id: self.receiver,
            name: name.into(),
            ..Default::default()
        })
    }

    pub(crate) fn ReflectString(&self, name: &str) -> IDLResult<DOMString> {
        Ok(self
            .Node()
            .AttributeValueUTF16(name)
            .map_or_else(DOMString::default, DOMString::Units))
    }

    pub(crate) fn SetReflectString(&self, name: &str, value: DOMString) -> IDLResult<()> {
        self.SetAttribute(name, value)
    }

    /// Element::setAttribute(name, value) for a no-namespace attribute, in
    /// the shape of `webapi_dom`'s setAttribute mutation.
    pub(crate) fn SetAttribute(&self, name: &str, value: DOMString) -> IDLResult<()> {
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: self.receiver,
            name: name.into(),
            value: value.ToText(),
            utf16_value: value.Units(),
            ..Default::default()
        })
    }

    /// The facade's answer for this dispatch.
    fn Finish(self, result: HostResult) -> Option<HTMLOperation> {
        Some(match self.pending.take() {
            Some(Pending::Mutation {
                mutation,
                popup_exceptions,
            }) => HTMLOperation::Mutate {
                mutation,
                result,
                popup_exceptions,
            },
            Some(Pending::FormValidation { member, arguments }) => {
                HTMLOperation::FormValidation { member, arguments }
            }
            Some(Pending::CheckValidity { report }) => HTMLOperation::CheckValidity { report },
            // IDLException::NotImplemented: the hand-written path keeps the
            // member.
            None if !result.handled => return None,
            None => HTMLOperation::Done(result),
        })
    }
}

/// Members whose native implementation is not in this area yet (or whose
/// Blink algorithm the DOM owner does not expose): the dispatch answers
/// "unhandled" and the caller keeps its existing path.
macro_rules! declined_getters {
    ($($name:ident -> $ret:ty),* $(,)?) => {
        $(fn $name(&self) -> ::webapi_bindings::idl::IDLResult<$ret> {
            Err(::webapi_bindings::idl::IDLException::NotImplemented)
        })*
    };
}
macro_rules! declined_setters {
    ($($name:ident($ty:ty)),* $(,)?) => {
        $(fn $name(&mut self, _value: $ty) -> ::webapi_bindings::idl::IDLResult<()> {
            Err(::webapi_bindings::idl::IDLException::NotImplemented)
        })*
    };
}
macro_rules! declined_operations {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty),* $(,)?) => {
        $(fn $name(&mut self, $($arg: $ty),*) -> ::webapi_bindings::idl::IDLResult<$ret> {
            $(let _ = $arg;)*
            Err(::webapi_bindings::idl::IDLException::NotImplemented)
        })*
    };
}
/// `[Reflect]` boolean attributes: `getter / setter = "content attribute"`.
macro_rules! reflect_boolean {
    ($($get:ident / $set:ident = $attribute:literal),* $(,)?) => {
        $(fn $get(&self) -> ::webapi_bindings::idl::IDLResult<bool> {
            self.ReflectBoolean($attribute)
        }
        fn $set(&mut self, value: bool) -> ::webapi_bindings::idl::IDLResult<()> {
            self.SetReflectBoolean($attribute, value)
        })*
    };
}
/// `[Reflect]` DOMString attributes: `getter / setter = "content attribute"`.
macro_rules! reflect_string {
    ($($get:ident / $set:ident = $attribute:literal),* $(,)?) => {
        $(fn $get(&self) -> ::webapi_bindings::idl::IDLResult<::webapi_bindings::idl::DOMString> {
            self.ReflectString($attribute)
        }
        fn $set(&mut self, value: ::webapi_bindings::idl::DOMString) -> ::webapi_bindings::idl::IDLResult<()> {
            self.SetReflectString($attribute, value)
        })*
    };
}
pub(crate) use declined_getters;
pub(crate) use declined_operations;
pub(crate) use declined_setters;
pub(crate) use reflect_boolean;
pub(crate) use reflect_string;

/// Whether node `index` implements the generated interface `interface`.
pub fn Implements(interface: &str, document: &Document, index: usize) -> bool {
    let node = document.Node(index);
    match interface {
        "HTMLInputElement" => node.IsHTMLElement("input"),
        "HTMLOptionElement" => node.IsHTMLElement("option"),
        "HTMLSelectElement" => node.IsHTMLElement("select"),
        "HTMLDialogElement" => node.IsHTMLElement("dialog"),
        "HTMLDetailsElement" => node.IsHTMLElement("details"),
        "HTMLImageElement" => node.IsHTMLElement("img"),
        _ => false,
    }
}

/// Dispatch `member` of the generated interface `interface` on node `index`
/// (wrapper id `receiver`), which implements it. `None` when the interface
/// declares no such member for `operation`, or when its native code is not
/// in this area yet (the caller's hand-written path keeps it).
pub fn Dispatch(
    interface: &str,
    document: &Document,
    index: usize,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HTMLOperation> {
    use crate::idl;
    let mut binding = HTMLElementBinding::new(document, index, receiver);
    let result = match interface {
        "HTMLInputElement" => {
            idl::DispatchHTMLInputElement(&mut binding, operation, member, arguments)?
        }
        "HTMLOptionElement" => {
            idl::DispatchHTMLOptionElement(&mut binding, operation, member, arguments)?
        }
        "HTMLSelectElement" => {
            idl::DispatchHTMLSelectElement(&mut binding, operation, member, arguments)?
        }
        "HTMLDialogElement" => {
            idl::DispatchHTMLDialogElement(&mut binding, operation, member, arguments)?
        }
        "HTMLDetailsElement" => {
            idl::DispatchHTMLDetailsElement(&mut binding, operation, member, arguments)?
        }
        "HTMLImageElement" => {
            idl::DispatchHTMLImageElement(&mut binding, operation, member, arguments)?
        }
        _ => return None,
    };
    binding.Finish(result)
}
