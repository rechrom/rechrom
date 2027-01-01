// Copyright The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
// input_type.cc:620-728; html_text_area_element.cc:728-750.
use super::text_field_input_type::TextString;
use input_values::step::StepRange;
use foundation::number_conversion::decimal::Decimal;

pub enum ConstraintValidationText {
    BadInputNumber,
    BadInputDateTime,
    ValueMissing,
    ValueMissingCheckbox,
    ValueMissingRadio,
    ValueMissingFile,
    ValueMissingMultipleFile,
    ValueMissingSelect,
    TypeMismatch,
    TypeMismatchURL,
    TypeMismatchEmail,
    PatternMismatch,
    TooLong { length: usize, limit: i32 },
    TooShort { length: usize, limit: i32 },
    StepMismatchCloseToLimit,
    StepMismatch,
    RangeInvalid { temporal: bool },
    ReversedRange,
    ValueNotEqual,
    RangeUnderflow { temporal: bool },
    RangeOverflow { temporal: bool },
}
/// Locale/translated-resource formatting only (Platform::QueryLocalizedString
/// over blink_strings.grd's IDS_FORM_VALIDATION_* entries; the embedding
/// declares English resources). Constraint decisions and numeric candidates
/// are made by the same retained InputType, never here.
#[derive(Clone, Copy, Default)]
pub struct ConstraintValidationLocale;

impl ConstraintValidationLocale {
    pub fn QueryValidationText(
        &self,
        kind: ConstraintValidationText,
        first: &[u16],
        second: &[u16],
    ) -> TextString {
        use ConstraintValidationText::*;
        let first = String::from_utf16_lossy(first);
        let second = String::from_utf16_lossy(second);
        let text = match kind {
            BadInputNumber => "Please enter a number.".into(),
            BadInputDateTime => "Please enter a valid value. The field is incomplete or has an invalid date.".into(),
            ValueMissing => "Please fill out this field.".into(),
            ValueMissingCheckbox => "Please check this box if you want to proceed.".into(),
            ValueMissingRadio => "Please select one of these options.".into(),
            ValueMissingFile => "Please select a file.".into(),
            ValueMissingMultipleFile => "Please select one or more files.".into(),
            ValueMissingSelect => "Please select an item in the list.".into(),
            TypeMismatch => "Invalid value.".into(),
            TypeMismatchURL => "Please enter a URL.".into(),
            TypeMismatchEmail => "Please enter an email address.".into(),
            PatternMismatch => "Please match the requested format.".into(),
            TooLong { length, limit } => format!("Please shorten this text to {limit} characters or less (you are currently using {length} characters)."),
            TooShort { length: 1, limit } => format!("Please lengthen this text to {limit} characters or more (you are currently using 1 character)."),
            TooShort { length, limit } => format!("Please lengthen this text to {limit} characters or more (you are currently using {length} characters)."),
            StepMismatchCloseToLimit => format!("Please enter a valid value. The nearest valid value is {first}."),
            StepMismatch => format!("Please enter a valid value. The two nearest valid values are {first} and {second}."),
            RangeInvalid { temporal: false } => format!("Minimum value ({first}) must be less than the maximum value ({second})."),
            RangeInvalid { temporal: true } => format!("Minimum date ({first}) must come before Maximum date ({second})."),
            ReversedRange => format!("Value must be between {first} and {second}."),
            ValueNotEqual => format!("Value must be {first}."),
            RangeUnderflow { temporal: false } => format!("Value must be greater than or equal to {first}."),
            RangeUnderflow { temporal: true } => format!("Value must be {first} or later."),
            RangeOverflow { temporal: false } => format!("Value must be less than or equal to {first}."),
            RangeOverflow { temporal: true } => format!("Value must be {first} or earlier."),
        };
        text.encode_utf16().collect()
    }
    /// NumberInputType/BaseTemporalInputType::LocalizeValue. The value has
    /// already been serialized by the owning input type.
    pub fn LocalizeValue(&self, _kind: input_values::kind::Type, value: &[u16]) -> TextString {
        value.to_vec()
    }
}
#[derive(Clone, Copy)]
pub(super) enum NumericValidationText {
    InvalidRange,
    ReversedRange,
    NotEqual,
    Underflow,
    Overflow,
    LocalizedValue,
}
pub(super) fn NumericValidationMessage(
    numeric_value: Decimal,
    range: StepRange,
    mut text: impl FnMut(NumericValidationText, Decimal, Decimal) -> TextString,
    locale: &ConstraintValidationLocale,
) -> TextString {
    use NumericValidationText::*;
    if !numeric_value.IsFinite() {
        return Vec::new();
    }
    let min = range.Minimum();
    let max = range.Maximum();
    if min > max && !range.HasReversedRange() {
        return text(InvalidRange, min, max);
    }
    if range.HasReversedRange() && numeric_value < min && numeric_value > max {
        return text(ReversedRange, min, max);
    }
    if numeric_value != min && min == max {
        return text(NotEqual, min, max);
    }
    if numeric_value < min {
        return text(Underflow, min, max);
    }
    if numeric_value > max {
        return text(Overflow, max, min);
    }
    if range.StepMismatch(numeric_value) {
        debug_assert!(range.HasStep());
        let candidate1 = range.ClampValue(numeric_value);
        let localized1 = text(LocalizedValue, candidate1, candidate1);
        let candidate2 = if candidate1 < numeric_value {
            candidate1 + range.Step()
        } else {
            candidate1 - range.Step()
        };
        if !candidate2.IsFinite() || candidate2 < min || candidate2 > max {
            return locale.QueryValidationText(
                ConstraintValidationText::StepMismatchCloseToLimit,
                &localized1,
                &[],
            );
        }
        let localized2 = text(LocalizedValue, candidate2, candidate2);
        let (first, second) = if candidate1 < candidate2 {
            (&localized1, &localized2)
        } else {
            (&localized2, &localized1)
        };
        return locale.QueryValidationText(ConstraintValidationText::StepMismatch, first, second);
    }
    Vec::new()
}
