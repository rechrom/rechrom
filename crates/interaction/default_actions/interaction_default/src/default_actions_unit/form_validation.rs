//! Live DOM projection into Chromium's ListedElement and InputType validity.
//! No value, checkedness, custom error or validity result is owned by bindings.
use super::default_event::DefaultEvent;
use super::{DefaultActionState, InputTypeContext, InteractionDocument, ReadNode};
use crate::core::html::forms::base_text_input_type::ScriptRegexpFactory;
pub use crate::core::html::forms::constraint_validation_message::{
    ConstraintValidationLocale, ConstraintValidationText,
};
use crate::core::html::forms::{
    base_text_input_type::{NeedsToCheckDirtyFlag::kCheckDirtyFlag, PatternCache},
    html_text_area_element::HTMLTextAreaElement,
    input_validation::{self, InputValidationFacts},
    listed_element::ValidityState,
};
use crate::core::html::forms::{
    html_input_element::HTMLInputElement, input_type_view::InputTypeView,
};
use crate::core::html::parser::html_parser_idioms::NumberTypeParser;
use dom::{DOMFormControlClass as C, DOMInputType as T};
pub use input_validation::ValidationRequired;
pub use input_values::date::DateTimeField;
use input_values::kind::IsTemporal;
use interaction_form_validation::{FormValidationInput, IFormValidationFrame, ValidationTarget};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};
use temporal_input::{
    ITemporalInputFrame, ITemporalInputSession, TemporalFocus, TemporalInput, TemporalKey,
};
/// ListedElement services shared by style and the Window. The caller
/// cannot reach input managers or mutate the underlying default actions.
pub struct FormValidation(Rc<DefaultActionState>);

impl FormValidation {
    pub fn Standalone(
        document: &InteractionDocument,
        patterns: Rc<dyn ScriptRegexpFactory>,
    ) -> Self {
        let state = Rc::new(DefaultActionState::new(
            Some(&crate::TemporalInputEngine),
            Default::default(),
        ));
        state.SetValidationPatternEngine(patterns);
        InstallStandaloneInputValueSanitizer(document, state.clone());
        Self(state)
    }

    pub fn ForFrame(state: Rc<DefaultActionState>) -> Self {
        Self(state)
    }

    pub fn RefreshControlValidity(
        &self,
        document: &InteractionDocument,
    ) -> Result<(), ValidationRequired> {
        RefreshControlValidity(document, &self.0)
    }

    pub fn ControlValidity(
        &self,
        document: &InteractionDocument,
        id: u64,
    ) -> Result<ControlValidation, ValidationRequired> {
        ControlValidity(document, &self.0, id)
    }

    pub fn MetaAccelerator(&self) -> bool {
        self.0.input_preferences.keyboard.meta_accelerator
    }
}

pub struct FormValidationState {
    locale: ConstraintValidationLocale,
    engine: RefCell<Option<Rc<dyn ScriptRegexpFactory>>>,
    input_values: Rc<PageInputValueSanitizer>,
    message_anchors: RefCell<HashSet<dom::Node>>,
    patterns: RefCell<HashMap<dom::Node, Rc<PatternCache>>>,
}
impl FormValidationState {
    pub(super) fn new(
        numbers: NumberTypeParser,
        engine: Option<&dyn crate::ITemporalInputEngine>,
    ) -> Self {
        Self {
            // The embedding currently declares English resources. This is a
            // resource backend, never a fallback constraint algorithm.
            locale: ConstraintValidationLocale,
            engine: RefCell::new(None),
            input_values: Rc::new(PageInputValueSanitizer {
                temporal: engine.map(|engine| engine.Attach(&numbers)),
                numbers,
            }),
            message_anchors: RefCell::new(HashSet::new()),
            patterns: RefCell::new(HashMap::new()),
        }
    }
}
impl DefaultActionState {
    pub fn SetTemporalInputLocale(
        &self,
        locale: Rc<super::temporal_input_locale::TemporalInputLocaleData>,
    ) {
        if let Some(session) = self.TemporalInput() {
            session.SetLocale(locale);
        }
    }
    fn TemporalInput(&self) -> Option<&dyn ITemporalInputSession> {
        self.validation.input_values.temporal.as_deref()
    }

    pub fn SetValidationPatternEngine(&self, engine: Rc<dyn ScriptRegexpFactory>) {
        self.validation.patterns.borrow_mut().clear();
        *self.validation.engine.borrow_mut() = Some(engine);
    }
}
pub use crate::core::html::forms::input_validation::StepUpError;

/// HTMLInputElement::stepUp(n) / stepDown(n) (html_input_element.cc:
/// 321-327: `input_type_->StepUp(n)` / `StepUp(-1.0 * n)`) on the input
/// `index`: InputType::StepUp over the live element's type, value and
/// min / max / step / value attributes (`input_validation::StepUp`).
/// Returns the value to store with HTMLInputElement::SetValue(value,
/// kDispatchNoEvent), None when the step leaves the value as it is.
/// The NumberTypeParser is the stateless HTML number parser every
/// DefaultActionState builds.
pub fn StepUpControl(
    document: &dom::Document,
    index: usize,
    n: f64,
) -> Result<Option<Vec<u16>>, StepUpError> {
    let Some(kind) = document.InputType(index) else {
        return Err(StepUpError::NotSteppable);
    };
    let node = document.Node(index);
    let attribute = |name: &str| node.AttributeValueUTF16Slice(name).unwrap_or_default();
    let value = document.ControlValueUTF16(index);
    let min = attribute("min");
    let max = attribute("max");
    let original = attribute("value");
    let step = node.FindAttribute("step").map_or("", |a| a.value.as_str());
    let facts = InputValidationFacts {
        kind: super::input_types::SourceType(kind),
        value: &value,
        inner_editor_value: &[],
        required: false,
        disabled_or_readonly: false,
        checked: false,
        radio_group_value_missing: false,
        files_empty: true,
        multiple: false,
        dirty: false,
        user_edit: false,
        min_length: -1,
        max_length: -1,
        pattern: None,
        minimum: min,
        maximum: max,
        step,
        value_attribute: original,
    };
    let parser =
        crate::core::html::parser::html_parser_idioms::NumberTypeParser::FromDoubleConversion(
            Rc::new(foundation::number_conversion::double_conversion::ChromiumDoubleConversion),
        );
    input_validation::StepUp(&facts, n, &parser)
}

#[derive(Clone, Debug)]
pub struct ControlValidation {
    pub will_validate: bool,
    pub validity: ValidityState,
    pub message: Rc<[u16]>,
    pub sub_message: Rc<[u16]>,
}
// ValidationMessageClientImpl queries ListedElement after layout. Keep the
// validity algorithm and the input type caches in their owning package.
impl crate::validation::ValidationMessageSource for DefaultActionState {
    fn Message(
        &self,
        document: &InteractionDocument,
        control: u64,
    ) -> crate::validation::ControlMessage {
        use crate::validation::ControlMessage;
        let Ok(value) = ControlValidity(document, self, control) else {
            return ControlMessage::Unavailable;
        };
        if !value.will_validate || value.validity.valid() || value.message.is_empty() {
            return ControlMessage::Hidden;
        }
        ControlMessage::Invalid {
            message: value.message,
            sub_message: value.sub_message,
        }
    }
}

/// Finish dirty ListedElement caches before lending the immutable DOM to
/// selector matching. This reuses IDL/submission's owning validity evaluator.
pub fn RefreshControlValidity(
    document: &InteractionDocument,
    state: &DefaultActionState,
) -> Result<(), ValidationRequired> {
    let pending = document
        .borrow()
        .GetDocument()
        .PendingControlValidityNodeIds();
    for id in pending {
        ControlValidity(document, state, id)?;
    }
    Ok(())
}
/// Element getters and submission share InputType state and canonical DOM
/// owners, including the compiled pattern and partial date/time field editor.
pub fn ControlValidity(
    document: &InteractionDocument,
    state: &DefaultActionState,
    id: u64,
) -> Result<ControlValidation, ValidationRequired> {
    let mut owner = document.borrow_mut();
    let d = owner.GetDocumentMut();
    let Some(i) = d.FindNodeById(id) else {
        return Ok(ControlValidation {
            will_validate: false,
            validity: ValidityState::default(),
            message: Rc::from([]),
            sub_message: Rc::from([]),
        });
    };
    d.UpdateControlWillValidate(i);
    let will_validate = d.CachedControlWillValidate(i).unwrap_or(false);
    let mut validity = ValidityState::default();
    let mut message: Rc<[u16]> = Rc::from([]);
    let mut sub_message: Rc<[u16]> = Rc::from([]);
    let locale = state.validation.locale;
    // HTMLInputElement::IsInRange / IsOutOfRange; false for other controls.
    let mut range_state = (false, false);
    match d.FormControlClass(i) {
        Some(C::Input) => {
            let kind = d.InputType(i).expect("input type owner");
            let node = d.Node(i);
            let attribute = |name: &str| node.AttributeValueUTF16Slice(name).unwrap_or_default();
            let value = d.ControlValueUTF16(i);
            let inner = d.TextControlInnerEditorValueUTF16(i);
            let min = attribute("min");
            let max = attribute("max");
            let original = attribute("value");
            let step = node.FindAttribute("step").map_or("", |a| a.value.as_str());
            let group_missing = kind == T::kRadio
                && node
                    .FindAttribute("name")
                    .is_some_and(|a| !a.value.is_empty())
                && {
                    let (required, checked) = if let Some(scope) = d.RadioGroupScopeFor(i) {
                        let name = &node.FindAttribute("name").unwrap().value;
                        (
                            d.RadioIsInRequiredGroup(i),
                            d.RadioCheckedButtonForGroup(scope, name).is_some(),
                        )
                    } else {
                        let members = d.RadioGroupNodeIds(i);
                        (
                            members.iter().any(|&id| {
                                d.FindNodeById(id)
                                    .is_some_and(|n| d.Node(n).FindAttribute("required").is_some())
                            }),
                            members
                                .iter()
                                .any(|&id| d.FindNodeById(id).is_some_and(|n| d.ControlChecked(n))),
                        )
                    };
                    crate::core::html::forms::radio_input_type::RadioInputType::ValueMissingWithGroup(required,checked)
                };
            let facts = InputValidationFacts {
                kind: super::input_types::SourceType(kind),
                value: &value,
                inner_editor_value: &inner,
                required: node.FindAttribute("required").is_some(),
                disabled_or_readonly: d.IsDisabledFormControl(i)
                    || (kind.SupportsReadOnly() && node.FindAttribute("readonly").is_some()),
                checked: d.ControlChecked(i),
                radio_group_value_missing: group_missing,
                files_empty: d.InputFiles(i).is_none_or(|files| files.length() == 0),
                multiple: node.FindAttribute("multiple").is_some(),
                dirty: d.HasDirtyControlValue(i),
                user_edit: d.TextControlLastChangeWasUserEdit(i),
                min_length: d.TextControlMinLength(i),
                max_length: d.TextControlMaxLength(i),
                pattern: node.AttributeValueUTF16Slice("pattern"),
                minimum: min,
                maximum: max,
                step,
                value_attribute: original,
            };
            let pattern = state
                .validation
                .patterns
                .borrow_mut()
                .entry(d.NodeHandle(i))
                .or_default()
                .clone();
            let engine = state.validation.engine.borrow().clone();
            // html_input_element.cc:1861-1867: willValidate() &&
            // input_type_->IsInRange(Value()) / IsOutOfRange(Value()).
            if will_validate {
                range_state = input_validation::RangeState(&facts, &state.numbers);
            }
            validity = input_validation::Evaluate(
                &facts,
                &pattern,
                engine.as_deref(),
                &state.numbers,
                |value| {
                    String::from_utf16(value)
                        .ok()
                        .is_some_and(|value| url::Url::parse(&value).is_ok())
                },
            )?;
            if IsTemporal(kind) {
                validity.bad_input = state
                    .TemporalInput()
                    .is_some_and(|session| session.HasBadInput(d, i, &value));
            }
            message =
                input_validation::ValidationMessage(&facts, validity, &state.numbers, &locale)
                    .into();
            if validity.pattern_mismatch
                && !validity.bad_input
                && !validity.value_missing
                && !validity.type_mismatch
            {
                sub_message = Rc::from(attribute("title"));
            }
        }
        Some(C::TextArea) => {
            let value = d.ControlValueUTF16(i);
            validity.value_missing = crate::core::html::forms::text_field_input_type::TextFieldInputType::ValueMissingWithState(&value,d.Node(i).FindAttribute("required").is_some(),d.IsDisabledFormControl(i)||d.Node(i).FindAttribute("readonly").is_some());
            if will_validate {
                validity.too_long = HTMLTextAreaElement::TooLongWithState(
                    &value,
                    d.TextControlMaxLength(i),
                    kCheckDirtyFlag,
                    d.TextControlLastChangeWasUserEdit(i),
                );
                validity.too_short = HTMLTextAreaElement::TooShortWithState(
                    &value,
                    d.TextControlMinLength(i),
                    kCheckDirtyFlag,
                    d.TextControlLastChangeWasUserEdit(i),
                );
            }
        }
        Some(C::Select) => {
            if d.Node(i).FindAttribute("required").is_some() {
                let collection = d.SelectCollection(i);
                let selected =
                    collection
                        .OptionNodeIds()
                        .iter()
                        .enumerate()
                        .find_map(|(offset, &id)| {
                            let option = d.FindNodeById(id)?;
                            d.OptionSelected(option).then_some((offset, option))
                        });
                let placeholder = !d.SelectIsMultiple(i)
                    && d.SelectSize(i) <= 1
                    && collection
                        .OptionNodeIds()
                        .first()
                        .and_then(|&id| d.FindNodeById(id))
                        .is_some_and(|option| {
                            d.OptionValueUTF16(option).is_empty()
                                && collection.ListItemNodeIds().first()
                                    == Some(&d.Node(option).Id())
                        });
                validity.value_missing = crate::core::html::forms::html_select_element::HTMLSelectElement::ValueMissingWithState(
                    true,
                    selected.and_then(|(offset, _)| i32::try_from(offset).ok()),
                    placeholder,
                );
            }
        }
        _ => {}
    }
    if d.FormControlClass(i) == Some(C::TextArea) {
        let text = if validity.value_missing {
            Some(ConstraintValidationText::ValueMissing)
        } else if validity.too_long {
            Some(ConstraintValidationText::TooLong {
                length: d.ControlValueUTF16(i).len(),
                limit: d.TextControlMaxLength(i),
            })
        } else if validity.too_short {
            Some(ConstraintValidationText::TooShort {
                length: d.ControlValueUTF16(i).len(),
                limit: d.TextControlMinLength(i),
            })
        } else {
            None
        };
        if let Some(text) = text {
            message = locale.QueryValidationText(text, &[], &[]).into();
        }
    } else if d.FormControlClass(i) == Some(C::Select) && validity.value_missing {
        message = locale
            .QueryValidationText(ConstraintValidationText::ValueMissingSelect, &[], &[])
            .into();
    }
    let custom = d.ControlCustomValidationMessageUTF16(i);
    if d.ElementInternalsTargetIsFormAssociated(i) {
        let flags = d.ElementInternalsValidityFlags(i);
        validity = ValidityState {
            value_missing: flags & 1 != 0,
            type_mismatch: flags & 2 != 0,
            pattern_mismatch: flags & 4 != 0,
            too_long: flags & 8 != 0,
            too_short: flags & 16 != 0,
            range_underflow: flags & 32 != 0,
            range_overflow: flags & 64 != 0,
            step_mismatch: flags & 128 != 0,
            bad_input: flags & 256 != 0,
            custom_error: flags & 512 != 0,
        };
        if !validity.valid() {
            message = custom.clone();
        }
        if validity.pattern_mismatch {
            sub_message = d
                .Node(i)
                .AttributeValueUTF16Slice("title")
                .map(Rc::from)
                .unwrap_or_default();
        }
    } else {
        validity.custom_error = !custom.is_empty();
    }
    if !will_validate && !d.ElementInternalsTargetIsFormAssociated(i) {
        message = Rc::from([]);
        sub_message = Rc::from([]);
    } else if !custom.is_empty() && !d.ElementInternalsTargetIsFormAssociated(i) {
        message = custom;
        sub_message = Rc::from([]);
    }
    d.CommitControlValidity(i, validity.valid());
    d.CommitControlRangeState(i, range_state.0, range_state.1);
    Ok(ControlValidation {
        will_validate,
        validity,
        message,
        sub_message,
    })
}
/// One dispatch context supplies the same control facts that CSS and script
/// read, without retaining a DOM borrow across an invalid listener.
impl IFormValidationFrame for InputTypeContext<'_> {
    fn ListedElements(&self, form: u64) -> Rc<Vec<u64>> {
        super::input_types::ListedControlIds(self, form)
    }
    fn IsOwnedByForm(&self, form: u64, control: u64) -> bool {
        ReadNode(&self.document, control, |d, _, i| {
            d.FormOwner(i)
                .is_some_and(|owner| d.Node(owner).Id() == form)
        })
        .unwrap_or(false)
    }
    fn ShouldCheckValidity(&self, control: u64) -> bool {
        ReadNode(&self.document, control, |d, _, i| {
            d.IsFormAssociatedCustomElement(i)
                || matches!(
                    d.FormControlClass(i),
                    Some(C::Input | C::TextArea | C::Select | C::Button | C::Object)
                )
        })
        .unwrap_or(false)
    }
    fn IsInvalid(&self, control: u64) -> Result<bool, ValidationRequired> {
        let value = ControlValidity(&self.document, &self.default_action_state, control)?;
        Ok(value.will_validate && !value.validity.valid())
    }
    fn DocumentIdentity(&self) -> [u64; 2] {
        self.document.borrow().GetDocument().Token()
    }
    fn IsConnected(&self, control: u64) -> bool {
        ReadNode(&self.document, control, |d, _, i| {
            d.IsConnectedToDocument(i)
        })
        .unwrap_or(false)
    }
    fn DispatchInvalid(&self, control: u64) -> bool {
        // Source listed_element.cc checkValidity:
        // DispatchEvent(*Event::CreateCancelable(event_type_names::kInvalid));
        // anything but kNotCanceled suppresses the default action.
        use interaction_event_dispatch::core::dom::events::{
            event::{Event, EventRef},
            event_dispatch_result::DispatchEventResult,
        };
        let invalid = Event::CreateCancelable("invalid", self.clock.as_ref());
        self.DispatchEvent(control, EventRef::new(invalid)) != DispatchEventResult::kNotCanceled
    }
    fn HideValidationMessage(&self, control: u64) -> Result<(), ValidationRequired> {
        HideValidationMessage(self, control)
    }
    fn ValidationAnchorIsFocusable(&self, control: u64) -> bool {
        self.host.ElementIsFocusable(control)
    }
    fn ShowValidationMessage(&self, control: u64) -> Result<(), ValidationRequired> {
        ShowValidationMessage(self, control)
    }
}

pub fn CheckValidity(
    c: &InputTypeContext<'_>,
    target: ValidationTarget,
    report: bool,
) -> Result<bool, ValidationRequired> {
    let engine = c
        .FormValidationEngine()
        .ok_or(ValidationRequired::FormValidationEngine)?;
    engine.CheckValidity(&FormValidationInput {
        target,
        report,
        frame: c,
    })
}

fn ShowValidationMessage(c: &InputTypeContext<'_>, id: u64) -> Result<(), ValidationRequired> {
    // ValidationMessageClient is the OutputUnit's: the bubble leaves as an
    // effect of the frame's output handle.
    let output = c
        .output
        .clone()
        .ok_or(ValidationRequired::ValidationMessageClient)?;
    let anchor = ReadNode(&c.document, id, |d, _, i| {
        d.Node(d.ElementInternalsValidationAnchor(i)).Id()
    })
    .unwrap_or(id);
    c.FocusWithScriptTrigger(anchor);
    // Focus listeners may change constraints or detach the control. Re-read
    // the same ListedElement before showing its current message.
    let value = ControlValidity(&c.document, &c.default_action_state, id)?;
    let Some(identity) = ReadNode(&c.document, id, |d, _, i| {
        d.IsConnectedToDocument(i).then(|| d.NodeHandle(i))
    })
    .flatten() else {
        return Ok(());
    };
    c.default_action_state
        .validation
        .message_anchors
        .borrow_mut()
        .insert(identity);
    let document = c.DocumentIdentity();
    output.Emit(if value.message.is_empty() {
        interaction_output::ChromeEffect::HideValidationMessage {
            document,
            anchor: id,
        }
    } else {
        interaction_output::ChromeEffect::ShowValidationMessage {
            document,
            anchor: id,
            message: std::sync::Arc::from(&*value.message),
            sub_message: std::sync::Arc::from(&*value.sub_message),
        }
    });
    Ok(())
}
fn HideValidationMessage(c: &InputTypeContext<'_>, id: u64) -> Result<(), ValidationRequired> {
    let known = ReadNode(&c.document, id, |d, _, i| {
        c.default_action_state
            .validation
            .message_anchors
            .borrow()
            .contains(&d.NodeHandle(i))
    })
    .unwrap_or(false);
    if !known {
        return Ok(());
    }
    c.output
        .as_ref()
        .ok_or(ValidationRequired::ValidationMessageClient)?
        .Emit(interaction_output::ChromeEffect::HideValidationMessage {
            document: c.DocumentIdentity(),
            anchor: id,
        });
    Ok(())
}

/// The InputTypeView of a date, datetime-local, month, time or week input
/// (MultipleFieldsTemporalInputTypeBase over its DateTimeEditElement fields;
/// InputType::CreateView).
pub fn CreateTemporalInputTypeView<'a>(
    element: HTMLInputElement<'a>,
) -> Box<dyn InputTypeView<'a> + 'a> {
    Box::new(PageTemporalInput { element })
}
struct PageTemporalInput<'a> {
    element: HTMLInputElement<'a>,
}
impl<'a> InputTypeView<'a> for PageTemporalInput<'a> {
    fn GetElement(&self) -> &HTMLInputElement<'a> {
        &self.element
    }
    // MultipleFieldsTemporalInputTypeView::HandleKeydownEvent
    // (multiple_fields_temporal_input_type_view.cc) -> ForwardEvent ->
    // DateTimeEditElement::DefaultEventHandler: the event goes to the focused
    // field. A key at a focused field is handled by that field's own default
    // handler first (`HandleDateTimeFieldKeyboardEvent`), so only an event
    // dispatched at the input itself while one of its fields has focus
    // reaches the field from here.
    fn HandleKeydownEvent(&self, event: &DefaultEvent<'_>) {
        self.ForwardToFocusedField(event);
    }
    fn HandleKeypressEvent(&self, event: &DefaultEvent<'_>) {
        self.ForwardToFocusedField(event);
    }
    // Source: multiple_fields_temporal_input_type_view.cc:413-428.
    fn HandleFocusInEvent(
        &self,
        old_focused_element: Option<u64>,
        focus_type: crate::public::mojom::input::focus_type::FocusType,
    ) {
        use crate::public::mojom::input::focus_type::FocusType;

        let c = self.element.Context();
        if let Some(editor) = c.default_action_state.TemporalInput() {
            editor.Focus(
                c.TemporalControl(self.element.NodeId()),
                match focus_type {
                    FocusType::kBackward => TemporalFocus::Backward,
                    FocusType::kForward => TemporalFocus::Forward,
                    _ => TemporalFocus::Other(old_focused_element),
                },
            );
        }
    }
}
impl PageTemporalInput<'_> {
    fn ForwardToFocusedField(&self, event: &DefaultEvent<'_>) {
        let Some(field) = event.RawTargetNodeId() else {
            return;
        };
        let c = self.element.Context();
        let host = self.element.NodeId();
        if field != host
            && ReadNode(&c.document, host, |d, _, i| {
                d.DateTimeEditFields(i)
                    .into_iter()
                    .any(|(index, _)| d.Node(index).Id() == field)
            }) == Some(true)
        {
            c.TemporalFieldKey(host, field, event);
        }
    }
}
/// DateTimeFieldElement::DefaultEventHandler (date_time_field_element.cc:
/// 54-70) for field `field` of a temporal input: its keydown / keypress edit
/// that field, or move focus to the previous or next field.
pub(crate) fn HandleDateTimeFieldKeyboardEvent<'a>(
    c: &InputTypeContext<'a>,
    field: u64,
    event: &DefaultEvent<'_>,
) {
    let Some(host) = ReadNode(&c.document, field, |d, _, i| {
        d.DateTimeFieldOwner(i).map(|host| d.Node(host).Id())
    })
    .flatten() else {
        return;
    };
    c.TemporalFieldKey(host, field, event);
}
impl InputTypeContext<'_> {
    fn TemporalControl(&self, node: u64) -> TemporalInput<'_> {
        TemporalInput {
            document: &self.document,
            node,
            frame: self,
        }
    }
    fn TemporalFieldKey(&self, host: u64, field: u64, event: &DefaultEvent<'_>) {
        let Some(editor) = self.default_action_state.TemporalInput() else {
            return;
        };
        let modifiers = event.Modifiers();
        let name;
        let key = if event.IsType("keydown") {
            name = event.Key();
            TemporalKey::Down {
                key: &name,
                alt: modifiers.alt,
            }
        } else if event.IsType("keypress") {
            TemporalKey::Press {
                code: event.CharCode(),
                timestamp: event
                    .Native()
                    .borrow()
                    .BaseEvent()
                    .PlatformTimeStamp()
                    .ToInternalValue(),
                modified: modifiers.control || modifiers.meta || modifiers.alt,
            }
        } else {
            return;
        };
        editor.HandleKey(self.TemporalControl(host), field, key, &|| {
            event.SetDefaultHandled()
        });
    }
}
impl ITemporalInputFrame for InputTypeContext<'_> {
    fn AdvanceBackward(&self) {
        self.host
            .AdvanceFocus(crate::public::mojom::input::focus_type::FocusType::kBackward);
    }
    fn FocusField(&self, field: u64) -> bool {
        use interaction_focus::core::dom::focus_params::{FocusParams, FocusTrigger};
        self.host
            .FocusWithParams(field, &FocusParams::WithTrigger(FocusTrigger::kUserGesture))
    }

    fn TypeAheadSettings(&self) -> Option<temporal_input::InteractionTextSettings> {
        self.default_action_state.TypeAheadSettings()
    }
    fn InvalidateValidity(&self, node: u64) {
        (self.emit_mutation)(&dom::dom_mutation::DOMMutation {
            mutation_type: dom::dom_mutation::DOMMutationType::kSetControlNeedsValidityCheck,
            target_node_id: node,
            ..Default::default()
        });
    }
    fn DispatchInputEvent(&self, node: u64) {
        InputTypeContext::DispatchInputEvent(self, node);
    }
    fn DispatchFormControlChangeEvent(&self, node: u64) {
        InputTypeContext::DispatchFormControlChangeEvent(self, node);
    }
}
// The Document keeps this service alive, including after frame detachment.
// Share only the converters and temporal controls needed for value updates.
struct PageInputValueSanitizer {
    numbers: NumberTypeParser,
    temporal: Option<Box<dyn ITemporalInputSession>>,
}
impl dom::input_value::DOMInputValueSanitizer for PageInputValueSanitizer {
    fn ValueMode(&self, kind: T) -> dom::input_value::DOMInputValueMode {
        super::input_types::InputValueMode(kind)
    }
    fn SanitizeValue(&self, request: dom::input_value::DOMInputValueRequest<'_>) -> Rc<[u16]> {
        let facts = InputValidationFacts {
            kind: super::input_types::SourceType(request.kind),
            value: &request.proposed,
            inner_editor_value: &[],
            required: false,
            disabled_or_readonly: false,
            checked: false,
            radio_group_value_missing: false,
            files_empty: true,
            multiple: request.multiple,
            dirty: false,
            user_edit: false,
            min_length: -1,
            max_length: -1,
            pattern: None,
            minimum: request.minimum,
            maximum: request.maximum,
            step: request.step,
            value_attribute: request.value_attribute,
        };
        let value = crate::core::html::forms::input_value::SanitizeValue(&facts, &self.numbers);
        if value.as_slice() == request.proposed.as_ref() {
            request.proposed
        } else {
            value.into()
        }
    }
    fn DidCommitValue(&self, identity: dom::Node, kind: T, value: &[u16], revision: u64) {
        if let Some(session) = &self.temporal {
            session.DidCommitValue(identity, kind, value, revision);
        }
    }
}
pub fn InstallInputValueSanitizer(document: &InteractionDocument, state: Rc<DefaultActionState>) {
    document
        .borrow_mut()
        .GetDocumentMut()
        .InstallInputValueSanitizer(state.validation.input_values.clone());
}

/// Standalone DOM bindings use the identical source value lifecycle.
pub fn InstallStandaloneInputValueSanitizer(
    document: &InteractionDocument,
    state: Rc<DefaultActionState>,
) {
    InstallInputValueSanitizer(document, state);
}

pub fn SaveTemporalFields(c: &InputTypeContext<'_>, node: u64) -> Option<Vec<Rc<[u16]>>> {
    let editor = c.default_action_state.TemporalInput()?;
    ReadNode(&c.document, node, |d, _, i| editor.SaveFields(d, i)).flatten()
}
pub fn RestoreTemporalFields(c: &InputTypeContext<'_>, node: u64, state: &[Rc<[u16]>]) -> bool {
    c.default_action_state
        .TemporalInput()
        .is_some_and(|editor| editor.RestoreFields(c.TemporalControl(node), state))
}
