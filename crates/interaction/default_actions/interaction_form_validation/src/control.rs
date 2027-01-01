//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! ListedElement and HTMLInputElement constraint evaluation over a borrowed DOM.
//! Only the frame commits the result, before any invalid event can run.
use crate::{
    base_text_input_type::{PatternCache, ScriptRegexpFactory},
    constraint_validation_message::{ConstraintValidationLocale, ConstraintValidationText},
    input_validation::{self, InputValidationFacts},
    FormValidationEngine, ValidationRequired, ValidityState,
};
use dom::{DOMFormControlClass as C, DOMInputType as T};
use input_values::{kind::IsTemporal, number::NumberTypeParser};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

/// One cache per frame. Changing the script regexp factory invalidates all patterns.
#[derive(Default)]
pub struct ValidationPatterns {
    factory: RefCell<Option<Rc<dyn ScriptRegexpFactory>>>,
    cache: RefCell<HashMap<dom::Node, Rc<PatternCache>>>,
}

impl ValidationPatterns {
    pub fn SetFactory(&self, factory: Rc<dyn ScriptRegexpFactory>) {
        self.cache.borrow_mut().clear();
        *self.factory.borrow_mut() = Some(factory);
    }
}

/// Synchronous read of a live ListedElement. The temporal editor owns partially
/// entered fields and the textarea owns its API length and dirty-value rules.
pub struct ControlValidationInput<'a> {
    pub document: &'a dom::Document,
    pub index: usize,
    pub will_validate: bool,
    pub numbers: &'a NumberTypeParser,
    pub patterns: &'a ValidationPatterns,
    pub temporal_bad_input: &'a dyn Fn(&[u16]) -> bool,
    pub textarea_limits: &'a dyn Fn(&[u16]) -> (bool, bool),
}

#[derive(Clone, Debug)]
pub struct ControlValidation {
    pub will_validate: bool,
    pub in_range: bool,
    pub out_of_range: bool,
    pub validity: ValidityState,
    pub message: Rc<[u16]>,
    pub sub_message: Rc<[u16]>,
}
impl FormValidationEngine {
    pub(crate) fn Evaluate(
        &self,
        input: ControlValidationInput<'_>,
    ) -> Result<ControlValidation, ValidationRequired> {
        let d = input.document;
        let i = input.index;
        let will_validate = input.will_validate;
        let mut validity = ValidityState::default();
        let mut message: Rc<[u16]> = Rc::from([]);
        let mut sub_message: Rc<[u16]> = Rc::from([]);
        let locale = ConstraintValidationLocale;
        // HTMLInputElement::IsInRange / IsOutOfRange; false for other controls.
        let mut range_state = (false, false);
        match d.FormControlClass(i) {
            Some(C::Input) => {
                let kind = d.InputType(i).expect("input type owner");
                let node = d.Node(i);
                let attribute =
                    |name: &str| node.AttributeValueUTF16Slice(name).unwrap_or_default();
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
                                    d.FindNodeById(id).is_some_and(|n| {
                                        d.Node(n).FindAttribute("required").is_some()
                                    })
                                }),
                                members.iter().any(|&id| {
                                    d.FindNodeById(id).is_some_and(|n| d.ControlChecked(n))
                                }),
                            )
                        };
                        // radio_input_type.cc:65-94. Requiredness belongs to the group.
                        required && !checked
                    };
                let facts = InputValidationFacts {
                    kind: input_values::kind::SourceType(kind),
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
                let pattern = input
                    .patterns
                    .cache
                    .borrow_mut()
                    .entry(d.NodeHandle(i))
                    .or_default()
                    .clone();
                let engine = input.patterns.factory.borrow().clone();
                // html_input_element.cc:1861-1867: willValidate() &&
                // input_type_->IsInRange(Value()) / IsOutOfRange(Value()).
                if will_validate {
                    range_state = input_validation::RangeState(&facts, input.numbers);
                }
                validity = input_validation::Evaluate(
                    &facts,
                    &pattern,
                    engine.as_deref(),
                    input.numbers,
                    |value| {
                        String::from_utf16(value)
                            .ok()
                            .is_some_and(|value| url::Url::parse(&value).is_ok())
                    },
                )?;
                if IsTemporal(kind) {
                    validity.bad_input = (input.temporal_bad_input)(&value);
                }
                message =
                    input_validation::ValidationMessage(&facts, validity, input.numbers, &locale)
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
                validity.value_missing =
                    crate::text_field_input_type::TextFieldInputType::ValueMissingWithState(
                        &value,
                        d.Node(i).FindAttribute("required").is_some(),
                        d.IsDisabledFormControl(i) || d.Node(i).FindAttribute("readonly").is_some(),
                    );
                if will_validate {
                    (validity.too_long, validity.too_short) = (input.textarea_limits)(&value);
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
                    validity.value_missing =
                        crate::html_select_element::HTMLSelectElement::ValueMissingWithState(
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
        Ok(ControlValidation {
            will_validate,
            validity,
            message,
            sub_message,
            in_range: range_state.0,
            out_of_range: range_state.1,
        })
    }
}
