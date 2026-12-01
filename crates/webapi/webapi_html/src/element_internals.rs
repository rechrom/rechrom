//! ElementInternals and CustomStateSet (Blink core/html/custom/
//! element_internals.cc and custom_state_set.cc) behind the generated
//! `ElementInternalsImpl` / `CustomStateSetImpl` (idl/element_internals.idl,
//! idl/custom_state_set.idl, idl/validity_state_flags.idl). The DOM engine
//! owns the target-side data (form value and state, validity flags and
//! message, the custom states); one ElementInternals and one CustomStateSet
//! object per target element are wrappers of the Window's store
//! (`ElementInternalsObjects`, held by the facade like `ValidityStates`).
//!
//! The members that need the facade's services are host members of the
//! generated interfaces: `validity` (the target's ValidityState wrapper),
//! `labels` (its LabelsNodeList), `states` (this table's CustomStateSet
//! wrapper), `shadowRoot`, `willValidate` / `validationMessage` (the
//! target's constraint validation) and `checkValidity` / `reportValidity`
//! (the FormValidationHandler door continuation on the target).
//! HTMLElement.attachInternals is a host member as well (its object is a
//! store wrapper).

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dom::element_internals::ElementInternalsValue;
use dom::persistent_document::{DOMNamespace, DOMNodeType};
use dom::DOM;
use interaction::dispatch::bindings::script_invocation::ScriptNativeObject;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue};
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};

use crate::idl::{CustomStateSetImpl, ElementInternalsImpl, ValidityStateFlags};

/// ElementInternals of the custom element with wrapper id `target`
/// (HTMLElement::EnsureElementInternals).
pub struct NativeElementInternals {
    pub target: u64,
}

/// ElementInternals::states' CustomStateSet of the element `target`.
pub struct NativeCustomStateSet {
    pub target: u64,
}

impl ScriptNativeObject for NativeElementInternals {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "ElementInternals"
    }
}

impl ScriptNativeObject for NativeCustomStateSet {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "CustomStateSet"
    }
}

/// The ElementInternals and CustomStateSet of each target element (the
/// element's rare data `element_internals_` and the internals'
/// `custom_states_`): kept by the store owner so their wrapper identity is
/// stable.
#[derive(Default)]
pub struct ElementInternalsObjects {
    internals: RefCell<HashMap<u64, Rc<NativeElementInternals>>>,
    states: RefCell<HashMap<u64, Rc<NativeCustomStateSet>>>,
}

impl ElementInternalsObjects {
    pub fn Internals(&self, target: u64) -> Rc<NativeElementInternals> {
        self.internals
            .borrow_mut()
            .entry(target)
            .or_insert_with(|| Rc::new(NativeElementInternals { target }))
            .clone()
    }
    pub fn States(&self, target: u64) -> Rc<NativeCustomStateSet> {
        self.states
            .borrow_mut()
            .entry(target)
            .or_insert_with(|| Rc::new(NativeCustomStateSet { target }))
            .clone()
    }
}

/// The services ElementInternals' native members borrow from the facade.
pub struct ElementInternalsServices<'a> {
    /// A ControlValue argument: a string, a File or a FormData
    /// (`Some(None)` for null; `None` when not convertible).
    pub form_value: &'a dyn Fn(&HostValue) -> Option<Option<ElementInternalsValue>>,
    /// The IDL exception of a DOM engine exception.
    pub dom_exception: &'a dyn Fn(&dom::error::DOMException) -> IDLException,
}

/// HTMLElement::attachInternals (html_element.cc AttachInternals) on the
/// element with wrapper id `target`: the DOM owner's checks (custom
/// element, not already attached, not disabled), then the element's
/// ElementInternals.
pub fn AttachInternals(document: &Rc<RefCell<DOM>>, target: u64) -> Result<(), dom::error::DOMException> {
    let mut owner = document.borrow_mut();
    let d = owner.GetDocumentMut();
    let Some(i) = d.FindNodeById(target) else {
        return Err(dom::error::DOMException {
            kind: dom::error::DOMExceptionKind::NotSupportedError,
            message: "Unable to attach ElementInternals to a non-custom element.",
        });
    };
    d.AttachElementInternals(i)
}

/// ElementInternals::IsTargetFormAssociated's NotSupportedError
/// (element_internals.cc): the members of a form-associated custom
/// element throw for any other target.
pub fn RequireFormAssociated(document: &Rc<RefCell<DOM>>, target: u64) -> Result<usize, dom::error::DOMException> {
    let owner = document.borrow();
    let d = owner.GetDocument();
    match d.FindNodeById(target) {
        Some(i) if d.ElementInternalsTargetIsFormAssociated(i) => Ok(i),
        _ => Err(dom::error::DOMException {
            kind: dom::error::DOMExceptionKind::NotSupportedError,
            message: "The target element is not a form-associated custom element.",
        }),
    }
}

/// The receiver of one generated ElementInternals member.
pub struct ElementInternalsBinding<'a> {
    pub document: &'a Rc<RefCell<DOM>>,
    pub services: &'a ElementInternalsServices<'a>,
    pub target: u64,
}

impl ElementInternalsBinding<'_> {
    fn FormAssociated(&self) -> IDLResult<usize> {
        RequireFormAssociated(self.document, self.target)
            .map_err(|error| (self.services.dom_exception)(&error))
    }
    fn ControlValue(&self, value: &HostValue, what: &str) -> IDLResult<Option<ElementInternalsValue>> {
        (self.services.form_value)(value).ok_or_else(|| {
            IDLException::TypeError(format!(
                "Failed to execute 'setFormValue' on 'ElementInternals': The provided {what} is not of type '(File or USVString or FormData)'."
            ))
        })
    }
}

// The ValidityStateFlags bits of the DOM owner's validity (the
// ValidityState flag order of form_validation).
const VALIDITY_FLAGS: usize = 10;

// cpp: third_party/blink/renderer/core/html/custom/element_internals.cc
impl ElementInternalsImpl for ElementInternalsBinding<'_> {
    // ElementInternals::setFormValue (element_internals.cc:96-130): the
    // state defaults to the value.
    fn setFormValue(&mut self, value: HostValue, state: Option<HostValue>) -> IDLResult<()> {
        let index = self.FormAssociated()?;
        let value = self.ControlValue(&value, "value")?;
        let state = match state {
            Some(state) => self.ControlValue(&state, "state")?,
            None => value.clone(),
        };
        self.document
            .borrow_mut()
            .GetDocumentMut()
            .SetElementInternalsFormValue(index, value, state);
        Ok(())
    }

    // ElementInternals::formForBinding: the target's form owner.
    fn formForBinding(&self) -> IDLResult<Option<HostObjectRef>> {
        let index = self.FormAssociated()?;
        let owner = self.document.borrow();
        let d = owner.GetDocument();
        Ok(d.FormOwner(index).map(|form| HostObjectRef { id: d.Node(form).Id() }))
    }

    // ElementInternals::setValidity (element_internals.cc:144-185): a
    // nonempty message is required when any flag is set; the anchor must
    // be a shadow-including descendant of the target (the DOM owner's
    // check).
    fn setValidity(
        &mut self,
        flags: ValidityStateFlags,
        message: Option<DOMString>,
        anchor: Option<HostObjectRef>,
    ) -> IDLResult<()> {
        let index = self.FormAssociated()?;
        let bits: [bool; VALIDITY_FLAGS] = [
            flags.valueMissing,
            flags.typeMismatch,
            flags.patternMismatch,
            flags.tooLong,
            flags.tooShort,
            flags.rangeUnderflow,
            flags.rangeOverflow,
            flags.stepMismatch,
            flags.badInput,
            flags.customError,
        ];
        let bits = bits
            .iter()
            .enumerate()
            .fold(0u16, |bits, (bit, set)| if *set { bits | 1 << bit } else { bits });
        let message: Rc<[u16]> =
            message.map_or_else(|| Rc::from(Vec::new()), |message| message.ToUnits().into());
        if bits != 0 && message.is_empty() {
            return Err(IDLException::TypeError(
                "Failed to execute 'setValidity' on 'ElementInternals': The second argument should not be empty if one or more flags in the first argument are true.".into(),
            ));
        }
        let mut owner = self.document.borrow_mut();
        let d = owner.GetDocumentMut();
        let anchor = match anchor {
            None => None,
            Some(anchor) => match d.FindNodeById(anchor.id) {
                Some(anchor)
                    if d.Node(anchor).Type() == DOMNodeType::kElement
                        && d.Node(anchor).Namespace() == DOMNamespace::kHTML =>
                {
                    Some(anchor)
                }
                _ => {
                    return Err(IDLException::TypeError(
                        "Failed to execute 'setValidity' on 'ElementInternals': parameter 3 is not of type 'HTMLElement'.".into(),
                    ))
                }
            },
        };
        d.SetElementInternalsValidity(index, bits, message, anchor)
            .map_err(|error| (self.services.dom_exception)(&error))
    }
}

/// The receiver of one generated CustomStateSet member: the custom states
/// of the element `target` (custom_state_set.cc over the DOM owner's
/// ordered state set).
pub struct CustomStateSetBinding<'a> {
    pub document: &'a Rc<RefCell<DOM>>,
    pub target: u64,
}

impl CustomStateSetBinding<'_> {
    fn With<T>(&self, f: impl FnOnce(&mut dom::Document, usize) -> T) -> IDLResult<T> {
        let mut owner = self.document.borrow_mut();
        let d = owner.GetDocumentMut();
        let Some(index) = d.FindNodeById(self.target) else {
            return Err(IDLException::TypeError("Illegal invocation".into()));
        };
        Ok(f(d, index))
    }
}

// cpp: third_party/blink/renderer/core/html/custom/custom_state_set.cc
impl CustomStateSetImpl for CustomStateSetBinding<'_> {
    fn iterationItem(&mut self, index: u32) -> IDLResult<Option<DOMString>> {
        self.With(|d, i| d.ElementInternalsStateAt(i, index as usize).map(DOMString::Text))
    }
    fn size(&self) -> IDLResult<u32> {
        self.With(|d, i| {
            let mut size = 0;
            while d.ElementInternalsStateAt(i, size).is_some() {
                size += 1;
            }
            size as u32
        })
    }
    fn has(&mut self, key: DOMString) -> IDLResult<bool> {
        let key = key.ToText();
        self.With(|d, i| d.ElementInternalsHasState(i, &key))
    }
    // CustomStateSet::add: the state is added (in insertion order) and the
    // target's :state() matching invalidated by the DOM owner.
    fn add(&mut self, key: DOMString) -> IDLResult<()> {
        let key = key.ToText();
        self.With(|d, i| {
            d.ChangeElementInternalsState(i, Some(key), true);
        })
    }
    fn delete(&mut self, key: DOMString) -> IDLResult<bool> {
        let key = key.ToText();
        self.With(|d, i| d.ChangeElementInternalsState(i, Some(key), false))
    }
    fn clear(&mut self) -> IDLResult<()> {
        self.With(|d, i| {
            d.ChangeElementInternalsState(i, None, false);
        })
    }
}

/// Dispatch a member of the generated ElementInternals on `internals`.
pub fn DispatchElementInternals(
    document: &Rc<RefCell<DOM>>,
    services: &ElementInternalsServices<'_>,
    internals: &NativeElementInternals,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let mut binding = ElementInternalsBinding {
        document,
        services,
        target: internals.target,
    };
    crate::idl::DispatchElementInternals(&mut binding, operation, member, arguments)
}

/// Dispatch a member of the generated CustomStateSet on `states`.
pub fn DispatchCustomStateSet(
    document: &Rc<RefCell<DOM>>,
    states: &NativeCustomStateSet,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let mut binding = CustomStateSetBinding {
        document,
        target: states.target,
    };
    crate::idl::DispatchCustomStateSet(&mut binding, operation, member, arguments)
}
