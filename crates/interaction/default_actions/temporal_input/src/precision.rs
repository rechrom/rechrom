//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
use foundation::number_conversion::decimal::Decimal;
use input_values::{
    date as temporal_input_type,
    kind::Type,
    number::{decimal, NumberTypeParser},
    step::{AnyStepHandling, StepDescription, StepRange, StepValueShouldBe},
};
/// BaseTemporalInputType::ShouldHaveSecondField and
/// DateTimeEditBuilder::NeedMillisecondField. `any` uses the default step for
/// the editor layout, unlike constraint validation's kRejectAny.
pub fn TemporalPrecision(
    kind: Type,
    value: &[u16],
    minimum: &[u16],
    step: &str,
    parser: &NumberTypeParser,
) -> (bool, bool) {
    if !matches!(kind, Type::kTime | Type::kDateTimeLocal) {
        return (false, false);
    }
    let fields = temporal_input_type::DateTimeFieldsState::Parse(kind, value);
    let minimum = temporal_input_type::ParseToNumber(kind, minimum).map_or(decimal(0), decimal);
    let step = StepRange::ParseStep(
        AnyStepHandling::kAnyIsDefaultStep,
        StepDescription::new(
            60,
            0,
            1000,
            StepValueShouldBe::kScaledStepValueShouldBeInteger,
        ),
        step,
        parser,
    );
    let needs = |unit| {
        !minimum.Remainder(decimal(unit)).IsZero() || !step.Remainder(decimal(unit)).IsZero()
    };
    let milliseconds = fields.millisecond.is_some_and(|value| value != 0) || needs(1000);
    let seconds = fields.second.is_some_and(|value| value != 0) || milliseconds || needs(60000);
    (seconds, milliseconds)
}
/// Editor CreateStepRange(kAnyIsDefaultStep), carrying the source Decimal
/// values directly into DateTimeEditBuilder::CreateStep.
pub fn TemporalEditorStep(
    kind: Type,
    minimum: &[u16],
    value_attribute: &[u16],
    step: &str,
    parser: &NumberTypeParser,
) -> (Decimal, Decimal) {
    let (default, base, scale, mode) = match kind {
        Type::kDate => (
            1,
            0,
            86400000,
            StepValueShouldBe::kParsedStepValueShouldBeInteger,
        ),
        Type::kMonth => (1, 0, 1, StepValueShouldBe::kParsedStepValueShouldBeInteger),
        Type::kWeek => (
            1,
            -259200000,
            604800000,
            StepValueShouldBe::kParsedStepValueShouldBeInteger,
        ),
        Type::kTime | Type::kDateTimeLocal => (
            60,
            0,
            1000,
            StepValueShouldBe::kScaledStepValueShouldBeInteger,
        ),
        _ => unreachable!("temporal type"),
    };
    let base = temporal_input_type::ParseToNumber(kind, minimum)
        .or_else(|| temporal_input_type::ParseToNumber(kind, value_attribute))
        .map_or(decimal(base), decimal);
    (
        StepRange::ParseStep(
            AnyStepHandling::kAnyIsDefaultStep,
            StepDescription::new(default, 0, scale, mode),
            step,
            parser,
        ),
        base,
    )
}
