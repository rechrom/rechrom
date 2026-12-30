//! Live DOM projection into Chromium's ListedElement and InputType validity.
//! No value, checkedness, custom error or validity result is owned by bindings.
use super::default_event::DefaultEvent;
use super::temporal_input_locale::TemporalFieldLayout;
use super::{DefaultActionState, InputTypeContext, InteractionDocument, ReadNode};
use crate::core::html::forms::{
    html_input_element::HTMLInputElement, input_type_view::InputTypeView,
};
use dom::{DOMFormControlClass as C, DOMInputType as T};
pub use input_validation::ValidationRequired;
use crate::core::html::forms::base_text_input_type::ScriptRegexpFactory;
pub use crate::core::html::forms::constraint_validation_message::{
    ConstraintValidationLocale, ConstraintValidationText,
};
pub use crate::core::html::forms::temporal_input_type::DateTimeField;
use crate::core::html::forms::{
    base_text_input_type::{NeedsToCheckDirtyFlag::kCheckDirtyFlag, PatternCache},
    html_form_element::{FormControlValidity, HTMLFormElement},
    html_text_area_element::HTMLTextAreaElement,
    input_validation::{self, InputValidationFacts},
    listed_element::{self, ValidityState},
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
};
/// ListedElement services shared by style and the Window. The caller
/// cannot reach input managers or mutate the underlying default actions.
pub struct FormValidation(Rc<DefaultActionState>);

impl FormValidation {
    pub fn Standalone(document: &InteractionDocument, patterns: Rc<dyn ScriptRegexpFactory>) -> Self {
        let state = Rc::new(DefaultActionState::default());
        state.SetValidationPatternEngine(patterns);
        InstallStandaloneInputValueSanitizer(document, state.clone());
        Self(state)
    }

    pub fn ForFrame(state: Rc<DefaultActionState>) -> Self {
        Self(state)
    }

    pub fn RefreshControlValidity(&self, document: &InteractionDocument) -> Result<(), ValidationRequired> {
        RefreshControlValidity(document, &self.0)
    }

    pub fn ControlValidity(&self, document: &InteractionDocument, id: u64) -> Result<ControlValidation, ValidationRequired> {
        ControlValidity(document, &self.0, id)
    }

    pub fn MetaAccelerator(&self) -> bool {
        self.0.input_preferences.get().keyboard.meta_accelerator
    }
}

pub struct FormValidationState {
    locale: ConstraintValidationLocale,
    temporal_locale: RefCell<Option<Rc<super::temporal_input_locale::TemporalInputLocaleData>>>,
    engine: RefCell<Option<Rc<dyn ScriptRegexpFactory>>>,
    input_values: RefCell<Option<std::rc::Weak<dyn dom::input_value::DOMInputValueSanitizer>>>,
    message_anchors: RefCell<HashSet<dom::Node>>,
    temporal: RefCell<
        HashMap<
            dom::Node,
            Rc<
                RefCell<
                    crate::core::html::forms::temporal_input_type::TemporalInputType,
                >,
            >,
        >,
    >,
    patterns: RefCell<HashMap<dom::Node, Rc<PatternCache>>>,
}
impl Default for FormValidationState {
    fn default() -> Self {
        Self {
            // The embedding currently declares English resources. This is a
            // resource backend, never a fallback constraint algorithm.
            locale: ConstraintValidationLocale,
            temporal_locale: RefCell::new(None),
            engine: RefCell::new(None),
            input_values: RefCell::new(None),
            message_anchors: RefCell::new(HashSet::new()),
            temporal: RefCell::new(HashMap::new()),
            patterns: RefCell::new(HashMap::new()),
        }
    }
}
impl DefaultActionState {
    pub fn SetTemporalInputLocale(
        &self,
        locale: Rc<super::temporal_input_locale::TemporalInputLocaleData>,
    ) {
        *self.validation.temporal_locale.borrow_mut() = Some(locale);
        for owner in self.validation.temporal.borrow().values() {
            owner.borrow_mut().InvalidateLayout();
        }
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
    let attribute = |name: &str| node.AttributeValueUTF16(name).unwrap_or_else(|| Rc::from([]));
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
        minimum: &min,
        maximum: &max,
        step,
        value_attribute: &original,
    };
    let parser = crate::core::html::parser::html_parser_idioms::NumberTypeParser::FromDoubleConversion(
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
            let attribute = |name: &str| {
                node.AttributeValueUTF16(name)
                    .unwrap_or_else(|| Rc::from([]))
            };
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
                pattern: node.AttributeValueUTF16("pattern"),
                minimum: &min,
                maximum: &max,
                step,
                value_attribute: &original,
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
                let temporal = TemporalOwner(d, i, state);
                validity.bad_input = temporal.borrow().HasBadInput(&value);
            }
            message = input_validation::ValidationMessage(
                &facts,
                validity,
                &state.numbers,
                &locale,
            )
            .into();
            if validity.pattern_mismatch
                && !validity.bad_input
                && !validity.value_missing
                && !validity.type_mismatch
            {
                sub_message = attribute("title");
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
                .AttributeValueUTF16("title")
                .unwrap_or_else(|| Rc::from([]));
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
/// ListedElement::checkValidity's reads and invalid event over the live control.
pub(crate) struct Control<'a, 'b> {
    c: &'a InputTypeContext<'b>,
    id: u64,
    value: ControlValidation,
}
impl Control<'_, '_> {
    pub(crate) fn WillValidate(&self) -> bool {
        self.value.will_validate
    }
    pub(crate) fn Valid(&self) -> bool {
        self.value.validity.valid()
    }
    pub(crate) fn DispatchInvalid(&self) -> bool {
        // Source listed_element.cc checkValidity:
        // DispatchEvent(*Event::CreateCancelable(event_type_names::kInvalid));
        // anything but kNotCanceled suppresses the default action.
        use interaction_event_dispatch::core::dom::events::{
            event::{Event, EventRef},
            event_dispatch_result::DispatchEventResult,
        };
        let invalid = Event::CreateCancelable("invalid", self.c.clock.as_ref());
        self.c.DispatchEvent(self.id, EventRef::new(invalid)) != DispatchEventResult::kNotCanceled
    }
    pub(crate) fn IsConnected(&self) -> bool {
        ReadNode(&self.c.document, self.id, |d, _, i| {
            d.IsConnectedToDocument(i)
        })
        .unwrap_or(false)
    }
    pub(crate) fn DocumentIdentity(&self) -> [u64; 2] {
        self.c.document.borrow().GetDocument().Token()
    }
}
pub fn CheckControlValidity(
    c: &InputTypeContext<'_>,
    id: u64,
    report: bool,
) -> Result<bool, ValidationRequired> {
    let value = ControlValidity(&c.document, &c.default_action_state, id)?;
    let control = Control { c, id, value };
    let result = listed_element::CheckValidity(&control, report);
    if report && result.unhandled {
        ShowValidationMessage(c, id)?;
    }
    Ok(result.valid)
}
pub fn CheckControlValidityForForm(
    c: &InputTypeContext<'_>,
    id: u64,
    collect: bool,
) -> Result<FormControlValidity, ValidationRequired> {
    let value = ControlValidity(&c.document, &c.default_action_state, id)?;
    Ok(listed_element::CheckValidity(
        &Control { c, id, value },
        collect,
    ))
}
pub(crate) struct Form<'a, 'b> {
    c: &'a InputTypeContext<'b>,
    id: u64,
    error: Cell<Option<ValidationRequired>>,
}
impl Form<'_, '_> {
    pub(crate) fn ListedElements(&self) -> Box<dyn Iterator<Item = u64> + '_> {
        let ids = ReadNode(&self.c.document, self.id, |d, _, i| {
            d.ListedFormControlNodeIds(i)
        })
        .unwrap_or_default();
        Box::new((0..ids.len()).map(move |i| ids[i]))
    }
    pub(crate) fn IsOwnedByForm(&self, id: &u64) -> bool {
        ReadNode(&self.c.document, *id, |d, _, i| {
            d.FormOwner(i).is_some_and(|f| d.Node(f).Id() == self.id)
        })
        .unwrap_or(false)
    }
    pub(crate) fn ShouldCheckValidity(&self, id: &u64) -> bool {
        ReadNode(&self.c.document, *id, |d, _, i| {
            d.IsFormAssociatedCustomElement(i)
                || matches!(
                    d.FormControlClass(i),
                    Some(C::Input | C::TextArea | C::Select | C::Button | C::Object)
                )
        })
        .unwrap_or(false)
    }
    pub(crate) fn CheckValidity(&self, id: &u64, collect: bool) -> FormControlValidity {
        match CheckControlValidityForForm(self.c, *id, collect) {
            Ok(value) => value,
            Err(error) => {
                self.error.set(Some(error));
                FormControlValidity {
                    valid: false,
                    unhandled: false,
                }
            }
        }
    }
    pub(crate) fn HideVisibleValidationMessage(&self, id: &u64) {
        if let Err(error) = HideValidationMessage(self.c, *id) {
            self.error.set(Some(error));
        }
    }
    pub(crate) fn PrepareValidation(&self) {}
    pub(crate) fn ValidationAnchorOrHostIsFocusable(&self, id: &u64) -> bool {
        self.c.host.ValidationAnchorIsFocusable(*id)
    }
    pub(crate) fn ShowValidationMessage(&self, id: &u64) {
        if let Err(error) = ShowValidationMessage(self.c, *id) {
            self.error.set(Some(error));
        }
    }
}
pub fn CheckFormValidity(
    c: &InputTypeContext<'_>,
    id: u64,
    report: bool,
) -> Result<bool, ValidationRequired> {
    let form = Form {
        c,
        id,
        error: Cell::new(None),
    };
    let result = if report {
        HTMLFormElement::ValidateInteractivelyWithOperations(&form)
    } else {
        !HTMLFormElement::CheckInvalidControlsWithOperations(&form, None)
    };
    form.error.get().map_or(Ok(result), Err)
}
pub fn ValidateFormInteractively(
    c: &InputTypeContext<'_>,
    id: u64,
) -> Result<bool, ValidationRequired> {
    CheckFormValidity(c, id, true)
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

fn IsTemporal(kind: T) -> bool {
    matches!(
        kind,
        T::kDate | T::kDateTimeLocal | T::kMonth | T::kTime | T::kWeek
    )
}
fn TemporalOwner(
    d: &dom::Document,
    i: usize,
    state: &DefaultActionState,
) -> Rc<RefCell<crate::core::html::forms::temporal_input_type::TemporalInputType>> {
    let kind = super::input_types::SourceType(d.InputType(i).expect("temporal input"));
    let revision = d.ControlValueRevision(i);
    let value = d.ControlValueUTF16(i);
    let owner = state
        .validation
        .temporal
        .borrow_mut()
        .entry(d.NodeHandle(i))
        .or_insert_with(|| {
            Rc::new(RefCell::new(
                crate::core::html::forms::temporal_input_type::TemporalInputType::new(
                    kind, &value, revision,
                ),
            ))
        })
        .clone();
    owner.borrow_mut().SynchronizeValue(kind, &value, revision);
    let minimum = d
        .Node(i)
        .AttributeValueUTF16("min")
        .unwrap_or_else(|| Rc::from([]));
    let maximum = d
        .Node(i)
        .AttributeValueUTF16("max")
        .unwrap_or_else(|| Rc::from([]));
    let value_attribute = d
        .Node(i)
        .AttributeValueUTF16("value")
        .unwrap_or_else(|| Rc::from([]));
    let step = d
        .Node(i)
        .FindAttribute("step")
        .map_or("", |a| a.value.as_str());
    if !owner
        .borrow()
        .NeedsLayout(&minimum, &maximum, &value_attribute, step)
    {
        return owner;
    }
    let (seconds, milliseconds) =
        input_validation::TemporalPrecision(kind, &value, &minimum, step, &state.numbers);
    let layout = state
        .validation
        .temporal_locale
        .borrow()
        .as_ref()
        .and_then(|locale| locale.FieldLayout(d.InputType(i).unwrap(), seconds, milliseconds));
    let mut layout = layout
        .filter(|layout| !layout.order.is_empty())
        .unwrap_or_else(|| TemporalFieldLayout {
            order: crate::core::html::forms::temporal_input_type::FallbackFieldOrder(
                kind,
                seconds,
                milliseconds,
            ),
            month_labels: Vec::new(),
            ampm_labels: Vec::new(),
            current_year: None,
        });
    owner
        .borrow_mut()
        .SetFieldOrder(std::mem::take(&mut layout.order), &minimum, step);
    let (editor_step, base) = input_validation::TemporalEditorStep(
        kind,
        &minimum,
        &value_attribute,
        step,
        &state.numbers,
    );
    owner.borrow_mut().ConfigureFields(
        &maximum,
        &value_attribute,
        editor_step,
        base,
        layout.month_labels,
        layout.ampm_labels,
        layout.current_year,
    );
    owner
}
/// The InputTypeView of a date, datetime-local, month, time or week input
/// (MultipleFieldsTemporalInputTypeBase over its DateTimeEditElement fields;
/// InputType::CreateView).
pub fn CreateTemporalInputTypeView<'a>(
    element: HTMLInputElement<'a>,
) -> Box<dyn InputTypeView<'a> + 'a> {
    Box::new(PageTemporalInput {
        id: element.NodeId(),
        c: element.Context().clone(),
        element,
    })
}
struct PageTemporalInput<'a> {
    id: u64,
    c: InputTypeContext<'a>,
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
        if self.FieldSpans().is_empty() {
            return;
        }
        match focus_type {
            FocusType::kBackward => {
                self.c.host.AdvanceFocus(focus_type);
            }
            FocusType::kForward => self.FocusByOwner(None),
            _ => self.FocusByOwner(old_focused_element),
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
    let element = HTMLInputElement::new(c.clone(), host);
    PageTemporalInput {
        id: host,
        c: c.clone(),
        element,
    }
    .HandleFieldKeyboardEvent(event, Some(field));
}
impl PageTemporalInput<'_> {
    /// DateTimeEditElement::fields_: the field elements, in layout order,
    /// with their UA pseudo ids.
    fn FieldSpans(&self) -> Vec<(u64, &'static str)> {
        ReadNode(&self.c.document, self.id, |d, _, i| {
            d.DateTimeEditFields(i)
                .into_iter()
                .map(|(field, pseudo)| (d.Node(field).Id(), pseudo))
                .collect()
        })
        .unwrap_or_default()
    }
    /// DateTimeEditElement::FocusedField: the field that is the Document's
    /// focused element, read as the raw target of an event at the input.
    fn ForwardToFocusedField(&self, event: &DefaultEvent<'_>) {
        let Some(target) = event.RawTargetNodeId() else {
            return;
        };
        if target == self.id || !self.FieldSpans().iter().any(|(field, _)| *field == target) {
            return;
        }
        self.HandleFieldKeyboardEvent(event, Some(target));
    }
    fn FocusField(&self, field: u64) -> bool {
        use interaction_focus::core::dom::focus_params::{FocusParams, FocusTrigger};
        self.c
            .host
            .FocusWithParams(field, &FocusParams::WithTrigger(FocusTrigger::kUserGesture))
    }
    // Source: date_time_edit_element.cc:613-626 FocusByOwner and 647-657
    // FocusOnNextFocusableField(0).
    fn FocusByOwner(&self, old_focused_element: Option<u64>) {
        let fields = self.FieldSpans();
        if let Some(old) = old_focused_element {
            if fields.iter().any(|(field, _)| *field == old) && self.FocusField(old) {
                return;
            }
        }
        for (field, _) in fields {
            if self.FocusField(field) {
                return;
            }
        }
    }
    // The focused DateTimeEditElement field's keydown / keypress default
    // (DateTimeFieldElement::DefaultKeyboardEventHandler). `field` is the
    // DateTimeFieldElement the event is at; the field it shows becomes the
    // edited field, and a key that moves to another field moves focus to that
    // field's element (DateTimeEditElement::FocusOnNextField /
    // FocusOnPreviousField).
    fn HandleFieldKeyboardEvent(&self, event: &DefaultEvent<'_>, field: Option<u64>) {
        if !(event.IsType("keydown") || event.IsType("keypress")) {
            return;
        }
        let Some((owner, readonly, old_value)) = ReadNode(&self.c.document, self.id, |d, n, i| {
            if d.IsDisabledFormControl(i) {
                return None;
            }
            Some((
                TemporalOwner(d, i, &self.c.default_action_state),
                n.FindAttribute("readonly").is_some(),
                d.ControlValueUTF16(i),
            ))
        })
        .flatten() else {
            return;
        };
        if let Some(field) = field {
            let pseudo = ReadNode(&self.c.document, field, |d, _, i| d.DateTimeFieldPseudo(i)).flatten();
            let index = pseudo.and_then(|pseudo| owner.borrow().FieldIndexForPseudo(pseudo));
            if let Some(index) = index {
                owner.borrow_mut().SetFocusedFieldIndex(index);
            }
        }
        let field_before = owner.borrow().FocusedFieldIndex();
        let handled = if event.IsType("keydown") {
            owner
                .borrow_mut()
                .HandleKeydown(&event.Key(), event.Modifiers().alt, readonly)
        } else if !readonly
            && !event.Modifiers().control
            && !event.Modifiers().meta
            && !event.Modifiers().alt
        {
            let locale = self
                .c
                .default_action_state
                .validation
                .temporal_locale
                .borrow()
                .clone();
            let digit = if let Some(locale) = locale {
                locale.ConvertFromLocalizedDigit(event.CharCode())
            } else {
                event
                    .CharCode()
                    .checked_sub('0' as u32)
                    .filter(|digit| *digit <= 9)
            };
            let timestamp = Some(event.Native()).map_or(0, |native| {
                native
                    .borrow()
                    .BaseEvent()
                    .PlatformTimeStamp()
                    .ToInternalValue()
            });
            let mut editor = owner.borrow_mut();
            editor.HandleSymbol(
                event.CharCode(),
                timestamp,
                self.c.default_action_state.TypeAheadSettings(),
            ) || digit.is_some_and(|digit| editor.HandleDigit(digit))
        } else {
            false
        };
        // An unhandled keydown is followed by KeyboardEventManager's own
        // keypress, which the branch above handles.
        if !handled {
            return;
        }
        event.SetDefaultHandled();
        let new_value = owner.borrow().Value();
        let changed = old_value.as_ref() != new_value.as_slice();
        {
            let mut document = self.c.document.borrow_mut();
            let d = document.GetDocumentMut();
            let Some(i) = d.FindNodeById(self.id) else {
                return;
            };
            // MultipleFieldsTemporalInputTypeView::EditControlValueChanged
            // (multiple_fields_temporal_input_type_view.cc:205-222): an
            // empty value staying empty, or an unchanged one, only needs a
            // validity check; a new value is HTMLInputElement::
            // SetNonAttributeValueByUserEdit, which first records the value
            // before the first user edit.
            if changed {
                d.SetValueBeforeFirstUserEditIfNotSet(i);
                d.SetStoredControlValueUTF16(i, &new_value, true);
            }
            d.SetControlNeedsValidityCheck(i);
            d.TextControlSetUserEdited(i, true);
            owner.borrow_mut().DidCommitValue(d.ControlValueRevision(i));
            // The edited field shows its own (possibly partial) value:
            // DateTimeNumericFieldElement::SetValueAsInteger ->
            // UpdateVisibleValue, after the owner's value update.
            let fields = owner.borrow().Fields();
            let value = |field: Option<u32>| field.map(i64::from);
            d.SetDateTimeEditFieldValues(
                i,
                dom::DateTimeEditFieldValues {
                    year: value(fields.year),
                    month: value(fields.month),
                    day: value(fields.day),
                    week: value(fields.week),
                    hour: value(fields.hour),
                    minute: value(fields.minute),
                    second: value(fields.second),
                    millisecond: value(fields.millisecond),
                    ampm: value(fields.ampm),
                },
            );
        }
        (self.c.emit_mutation)(&dom::dom_mutation::DOMMutation {
            mutation_type: dom::dom_mutation::DOMMutationType::kSetControlNeedsValidityCheck,
            target_node_id: self.id,
            ..Default::default()
        });
        if changed {
            self.c.DispatchInputEvent(self.id);
        }
        // EditControlDidChangeValueByKeyboard (:476-480): DispatchFormControl
        // ChangeEvent, a change only when the value differs from the value
        // before the first user edit (text_control_element.cc:386-394).
        self.c.DispatchFormControlChangeEvent(self.id);
        // DateTimeEditElement::FocusOnNextField / FocusOnPreviousField: the
        // field the key moved to takes focus.
        let field_after = owner.borrow().FocusedFieldIndex();
        if field.is_some() && field_after != field_before {
            let pseudo = owner.borrow().FieldPseudoAt(field_after);
            if let Some((next, _)) = self
                .FieldSpans()
                .into_iter()
                .find(|(_, candidate)| Some(*candidate) == pseudo)
            {
                self.FocusField(next);
            }
        }
    }
}

struct PageInputValueSanitizer {
    state: Rc<DefaultActionState>,
}
impl dom::input_value::DOMInputValueSanitizer for PageInputValueSanitizer {
    fn ValueMode(&self, kind: T) -> dom::input_value::DOMInputValueMode {
        use dom::input_value::DOMInputValueMode as M;
        use crate::core::html::forms::input_type::{ValueMode, ValueModeForType};
        match ValueModeForType(super::input_types::SourceType(kind)) {
            ValueMode::kValue => M::Value,
            ValueMode::kDefault => M::Default,
            ValueMode::kDefaultOn => M::DefaultOn,
            ValueMode::kFilename => M::Filename,
        }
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
        let value = crate::core::html::forms::input_value::SanitizeValue(
            &facts,
            &self.state.numbers,
        );
        if value.as_slice() == request.proposed.as_ref() {
            request.proposed
        } else {
            value.into()
        }
    }
    fn DidCommitValue(
        &self,
        identity: dom::Node,
        kind: T,
        value: &[u16],
        revision: u64,
    ) {
        if IsTemporal(kind) {
            let source = super::input_types::SourceType(kind);
            let temporal=self.state.validation.temporal.borrow_mut().entry(identity).or_insert_with(||Rc::new(RefCell::new(crate::core::html::forms::temporal_input_type::TemporalInputType::new(source,value,revision)))).clone();
            temporal
                .borrow_mut()
                .SynchronizeValue(source, value, revision);
        } else {
            self.state
                .validation
                .temporal
                .borrow_mut()
                .remove(&identity);
        }
    }
}
pub fn InstallInputValueSanitizer(
    document: &InteractionDocument,
    state: Rc<DefaultActionState>,
) {
    let cached = state
        .validation
        .input_values
        .borrow()
        .as_ref()
        .and_then(|weak| weak.upgrade());
    let sanitizer = cached.unwrap_or_else(|| {
        let sanitizer: Rc<dyn dom::input_value::DOMInputValueSanitizer> =
            Rc::new(PageInputValueSanitizer {
                state: state.clone(),
            });
        *state.validation.input_values.borrow_mut() = Some(Rc::downgrade(&sanitizer));
        sanitizer
    });
    document
        .borrow_mut()
        .GetDocumentMut()
        .InstallInputValueSanitizer(sanitizer);
}

/// Standalone DOM bindings use the identical source value lifecycle.
pub fn InstallStandaloneInputValueSanitizer(
    document: &InteractionDocument,
    state: Rc<DefaultActionState>,
) {
    InstallInputValueSanitizer(document, state);
}

pub fn SaveTemporalFields(c: &InputTypeContext<'_>, node: u64) -> Option<Vec<Rc<[u16]>>> {
    ReadNode(&c.document, node, |d, _, i| {
        if !d.InputType(i).is_some_and(IsTemporal) {
            return None;
        }
        Some(
            TemporalOwner(d, i, &c.default_action_state)
                .borrow()
                .Fields()
                .SaveFormControlState(),
        )
    })
    .flatten()
}
pub fn RestoreTemporalFields(
    c: &InputTypeContext<'_>,
    node: u64,
    state: &[Rc<[u16]>],
) -> bool {
    let Some(owner) = ReadNode(&c.document, node, |d, _, i| {
        d.InputType(i)
            .is_some_and(IsTemporal)
            .then(|| TemporalOwner(d, i, &c.default_action_state))
    })
    .flatten() else {
        return false;
    };
    owner.borrow_mut().RestoreFields(crate::core::html::forms::temporal_input_type::DateTimeFieldsState::RestoreFormControlState(state));
    let value = owner.borrow().Value();
    {
        let mut document = c.document.borrow_mut();
        let d = document.GetDocumentMut();
        let Some(i) = d.FindNodeById(node) else {
            return true;
        };
        d.SetStoredControlValueUTF16(i, &value, false);
        d.SetControlValueDirty(i, true);
        owner.borrow_mut().DidCommitValue(d.ControlValueRevision(i));
    }
    (c.emit_mutation)(&dom::dom_mutation::DOMMutation {
        mutation_type: dom::dom_mutation::DOMMutationType::kSetControlNeedsValidityCheck,
        target_node_id: node,
        ..Default::default()
    });
    true
}
