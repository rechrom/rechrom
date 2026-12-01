//! ValidityState (Blink core/html/forms/validity_state.{h,cc}): the
//! [SameObject] `validity` of a listed form control or a form-associated
//! custom element (ElementInternals.validity). One native object per
//! control, a wrapper of the Window's store; its flags are the control's
//! constraint validation (`form_validation::CallFormValidation` over
//! Interaction's ControlValidity), read after the document borrow
//! (`HTMLOperation::FormValidation`). Replaces the bootstrap's ValidityState
//! class and its control WeakMaps.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use interaction::dispatch::bindings::script_invocation::ScriptNativeObject;
use javascript::javascript_runtime::HostValue;
use webapi_bindings::idl::{IDLException, IDLOperation, IDLResult};

use crate::bindings::HTMLOperation;
use crate::idl::ValidityStateImpl;

/// ListedElement::validity()'s object for the control with wrapper id
/// `control`.
pub struct NativeValidityState {
    pub control: u64,
}

impl ScriptNativeObject for NativeValidityState {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "ValidityState"
    }
}

/// The ValidityState of each control (ListedElement's `validity_state_`
/// member): kept by the store owner so a control's wrapper identity is
/// stable.
#[derive(Default)]
pub struct ValidityStates {
    by_control: RefCell<HashMap<u64, Rc<NativeValidityState>>>,
}

impl ValidityStates {
    /// The control's ValidityState, created on first use
    /// (ListedElement::validity).
    pub fn For(&self, control: u64) -> Rc<NativeValidityState> {
        self.by_control
            .borrow_mut()
            .entry(control)
            .or_insert_with(|| Rc::new(NativeValidityState { control }))
            .clone()
    }
}

/// The generated ValidityState members of one native object: each flag
/// is the control's validity read (validity_state.h: the ListedElement's
/// ValueMissing() ... Valid()).
struct ValidityStateBinding {
    pending: Cell<Option<&'static str>>,
}

impl ValidityStateBinding {
    fn Read(&self, flag: &'static str) -> IDLResult<bool> {
        self.pending.set(Some(flag));
        Err(IDLException::NotImplemented)
    }
}

impl ValidityStateImpl for ValidityStateBinding {
    fn valueMissing(&self) -> IDLResult<bool> {
        self.Read("valueMissing")
    }
    fn typeMismatch(&self) -> IDLResult<bool> {
        self.Read("typeMismatch")
    }
    fn patternMismatch(&self) -> IDLResult<bool> {
        self.Read("patternMismatch")
    }
    fn tooLong(&self) -> IDLResult<bool> {
        self.Read("tooLong")
    }
    fn tooShort(&self) -> IDLResult<bool> {
        self.Read("tooShort")
    }
    fn rangeUnderflow(&self) -> IDLResult<bool> {
        self.Read("rangeUnderflow")
    }
    fn rangeOverflow(&self) -> IDLResult<bool> {
        self.Read("rangeOverflow")
    }
    fn stepMismatch(&self) -> IDLResult<bool> {
        self.Read("stepMismatch")
    }
    fn badInput(&self) -> IDLResult<bool> {
        self.Read("badInput")
    }
    fn customError(&self) -> IDLResult<bool> {
        self.Read("customError")
    }
    fn valid(&self) -> IDLResult<bool> {
        self.Read("valid")
    }
}

/// A generated ValidityState member on `state`: the validity read the
/// facade runs on `state.control` (`HTMLOperation::FormValidation`).
/// `None` for a member ValidityState does not declare.
pub fn DispatchValidityState(
    _state: &NativeValidityState,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HTMLOperation> {
    let mut binding = ValidityStateBinding {
        pending: Cell::new(None),
    };
    let result =
        crate::idl::DispatchValidityState(&mut binding, operation, member, arguments)?;
    Some(match binding.pending.take() {
        Some(flag) => HTMLOperation::FormValidation {
            member: "__controlValidity",
            arguments: vec![HostValue::String(flag.into())],
        },
        None => HTMLOperation::Done(result),
    })
}
