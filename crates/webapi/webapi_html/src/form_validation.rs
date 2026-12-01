//! Constraint validation bindings (Blink core/html/forms/listed_element.cc,
//! validity_state.cc, ElementInternals' form-associated validity), moved
//! from crates/webapi/webapi/src/form_validation.rs and
//! crates/webapi/webapi/src/dom_bindings/form_validation.rs. The validity
//! evaluator and its retained state are Interaction's DefaultActionsUnit
//! (`interaction::default_actions_unit::form_validation`); this module
//! projects them to Web IDL and supplies the UA pattern engine.
//!
//! The UA validation regexp service uses the existing JavaScript engine's
//! isolated ScriptRegexp context, including UnicodeSets and backtrack budget.
use std::{cell::OnceCell, cell::RefCell, rc::Rc};

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom::DOM;
use interaction::default::core::html::forms::{
    base_text_input_type::{ScriptRegexp, ScriptRegexpFactory},
    input_validation::ValidationPatternEngine,
};
use interaction::input_type::DefaultActionState;
use javascript::javascript_runtime::{HostResult, HostValue};
use javascript::script_regexp::{RegexpCaseSensitivity, RegexpUnicodeMode, ScriptRegexpContext};
use webapi_bindings::host_result::{type_error, value};

struct Regexp(javascript::script_regexp::ScriptRegexp);
impl ScriptRegexp for Regexp {
    fn IsValid(&self) -> bool {
        self.0.IsValid()
    }
    fn ExceptionMessage(&self) -> String {
        self.0.ExceptionMessage().to_owned()
    }
    fn Match(&self, value: &[u16], start: usize) -> (i32, usize) {
        self.0.Match(value, start)
    }
}
struct Engine {
    context: Rc<ScriptRegexpContext>,
    email: OnceCell<Rc<dyn ScriptRegexp>>,
}
impl ScriptRegexpFactory for Engine {
    fn CreateUnicodeSetsCaseSensitive(&self, pattern: &[u16]) -> Rc<dyn ScriptRegexp> {
        Rc::new(Regexp(self.context.Compile(
            pattern,
            RegexpCaseSensitivity::Sensitive,
            false,
            RegexpUnicodeMode::UnicodeSets,
        )))
    }
    fn InvalidPatternConsoleMessage(&self, _: &[u16], _: &str) {}
}
impl ValidationPatternEngine for Engine {
    fn EnsureEmailRegexp(&self) -> Rc<dyn ScriptRegexp> {
        self.email
            .get_or_init(|| {
                Rc::new(Regexp(
                    self.context.Compile(
                        &interaction::default::core::html::forms::email_input_type::kEmailPattern
                            .encode_utf16()
                            .collect::<Vec<_>>(),
                        RegexpCaseSensitivity::AsciiInsensitive,
                        false,
                        RegexpUnicodeMode::Disabled,
                    ),
                ))
            })
            .clone()
    }
}
pub fn CreateValidationPatternEngine() -> Rc<dyn ValidationPatternEngine> {
    Rc::new(Engine {
        context: ScriptRegexpContext::new(),
        email: OnceCell::new(),
    })
}

/// Whether `member` is one of the validity host operations handled by
/// [`CallFormValidation`].
pub fn IsFormValidationMember(member: &str) -> bool {
    matches!(
        member,
        "__controlValidity" | "__validityBrand" | "setCustomValidity"
    )
}

/// `__validityBrand`, `setCustomValidity` and the `__controlValidity`
/// ValidityState / willValidate / validationMessage reads on a listed
/// form control or a form-associated custom element. `emit` is the
/// facade's DOM mutation emitter; it runs after the document borrow is
/// released.
pub fn CallFormValidation(
    document: &Rc<RefCell<DOM>>,
    state: &DefaultActionState,
    emit: &mut dyn FnMut(&DOMMutation),
    receiver: u64,
    member: &str,
    arguments: &[HostValue],
) -> HostResult {
    let allowed = {
        let owner = document.borrow();
        let d = owner.GetDocument();
        d.FindNodeById(receiver).is_some_and(|i| {
            if member == "__validityBrand" {
                if let Some(HostValue::String(expected)) = arguments.first() {
                    return d.Node(i).IsHTMLElement(expected);
                }
            }
            d.FormControlClass(i).is_some() || d.ElementInternalsTargetIsFormAssociated(i)
        })
    };
    if !allowed {
        return type_error("Illegal invocation");
    }
    if member == "__validityBrand" {
        return value(HostValue::Boolean(true));
    }
    if member == "setCustomValidity" {
        let message: Rc<[u16]> = match arguments.first() {
            Some(HostValue::String16(message)) => message.clone(),
            Some(HostValue::String(message)) => {
                message.encode_utf16().collect::<Vec<_>>().into()
            }
            _ => return type_error("Custom validity message conversion required"),
        };
        let mut owner = document.borrow_mut();
        let d = owner.GetDocumentMut();
        let i = d.FindNodeById(receiver).unwrap();
        d.SetControlCustomValidationMessageUTF16(i, message);
        drop(owner);
        emit(&DOMMutation {
            mutation_type: DOMMutationType::kSetControlNeedsValidityCheck,
            target_node_id: receiver,
            ..Default::default()
        });
        return HostResult::default();
    }
    let validation =
        match interaction::default_actions_unit::form_validation::ControlValidity(
            document, state, receiver,
        ) {
            Ok(validation) => validation,
            Err(error) => {
                return type_error(&format!("Form validation service required: {error:?}"))
            }
        };
    let property = match arguments.first() {
        Some(HostValue::String(property)) => property.as_str(),
        _ => return type_error("Validity property required"),
    };
    if property == "validationMessage" {
        return value(HostValue::String16(validation.message));
    }
    let validity = validation.validity;
    let result = match property {
        "willValidate" => validation.will_validate,
        "valueMissing" => validity.value_missing,
        "typeMismatch" => validity.type_mismatch,
        "patternMismatch" => validity.pattern_mismatch,
        "tooLong" => validity.too_long,
        "tooShort" => validity.too_short,
        "rangeUnderflow" => validity.range_underflow,
        "rangeOverflow" => validity.range_overflow,
        "stepMismatch" => validity.step_mismatch,
        "badInput" => validity.bad_input,
        "customError" => validity.custom_error,
        "valid" => validity.valid(),
        _ => return type_error("Unknown validity property"),
    };
    value(HostValue::Boolean(result))
}

/// Whether `id` has a ValidityState: a listed form control or a
/// form-associated custom element (ListedElement::validity,
/// ElementInternals::validity).
pub fn IsValidityControl(document: &Rc<RefCell<DOM>>, id: u64) -> bool {
    let owner = document.borrow();
    let d = owner.GetDocument();
    d.FindNodeById(id)
        .is_some_and(|i| d.FormControlClass(i).is_some() || d.ElementInternalsTargetIsFormAssociated(i))
}

/// Whether `id` may receive checkValidity / reportValidity: a listed form
/// control, a form-associated custom element or an HTMLFormElement.
pub fn IsValidationTarget(document: &Rc<RefCell<DOM>>, id: u64) -> bool {
    let owner = document.borrow();
    let d = owner.GetDocument();
    d.FindNodeById(id).is_some_and(|i| {
        d.FormControlClass(i).is_some()
            || d.ElementInternalsTargetIsFormAssociated(i)
            || d.Node(i).IsHTMLElement("form")
    })
}
