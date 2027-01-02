//! ICU4X implementation of the validated options passed by JSNumberFormat
//! and JSPluralRules. Both round to the selected precision before formatting.
use super::parts::{flatten, innermost, Parts};
use fixed_decimal::{Decimal, SignDisplay, SignedRoundingMode, UnsignedRoundingMode};
use icu_locale_core::Locale;
use std::fmt;
use writeable::Writeable;

const HALF_EXPAND: SignedRoundingMode =
    SignedRoundingMode::Unsigned(UnsignedRoundingMode::HalfExpand);

/// ECMA-402 SetNumberFormatDigitOptions results, as ICU's
/// number::Precision built by JSNumberFormat::SetDigitOptionsToFormatter.
#[derive(Debug, Clone, Copy)]
pub struct DigitOptions {
    pub minimum_integer: i16,
    pub minimum_fraction: i16,
    pub maximum_fraction: i16,
    /// 0 when significant-digit rounding is not selected.
    pub minimum_significant: i16,
    pub maximum_significant: i16,
}

impl DigitOptions {
    // FormatNumericToString: round half-expand to the selected precision,
    // then pad to the minimum digits.
    fn apply(&self, value: &mut Decimal) {
        if self.maximum_significant > 0 {
            let magnitude = value.absolute.nonzero_magnitude_start();
            value.round_with_mode(magnitude - self.maximum_significant + 1, HALF_EXPAND);
            value.absolute.trim_end();
            let magnitude = value.absolute.nonzero_magnitude_start();
            value
                .absolute
                .pad_end(magnitude - self.minimum_significant.max(1) + 1);
        } else {
            value.round_with_mode(-self.maximum_fraction, HALF_EXPAND);
            value.absolute.trim_end();
            value.absolute.pad_end(-self.minimum_fraction);
        }
        value.absolute.pad_start(self.minimum_integer);
    }
}

fn sign_display(name: &str) -> SignDisplay {
    match name {
        "never" => SignDisplay::Never,
        "always" => SignDisplay::Always,
        "exceptZero" => SignDisplay::ExceptZero,
        "negative" => SignDisplay::Negative,
        _ => SignDisplay::Auto,
    }
}

fn grouping(name: &str) -> icu_decimal::options::GroupingStrategy {
    use icu_decimal::options::GroupingStrategy;
    match name {
        "never" => GroupingStrategy::Never,
        "always" => GroupingStrategy::Always,
        "min2" => GroupingStrategy::Min2,
        _ => GroupingStrategy::Auto,
    }
}

// The non-literal text around a percent pattern's number: CLDR percent
// patterns carry the percent sign, a sign and spacing/bidi marks.
fn affix_parts(parts: &mut Parts, affix: &str) {
    for character in affix.chars() {
        let kind = match character {
            '%' | '\u{066A}' | '\u{FE6A}' | '\u{FF05}' | '\u{2030}' => "percentSign",
            '+' | '\u{FF0B}' => "plusSign",
            '-' | '\u{2212}' | '\u{FE63}' | '\u{FF0D}' => "minusSign",
            _ => "literal",
        };
        match parts.last_mut() {
            Some((last, text)) if *last == kind => text.push(character),
            _ => parts.push((kind, character.to_string())),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct NumberRequest<'a> {
    pub locale: &'a str,
    pub value: f64,
    /// Validated ECMA-402 options for finite decimal and percent numbers.
    pub style: &'a str,
    pub notation: &'a str,
    pub compact_display: &'a str,
    pub digits: DigitOptions,
    pub compact_default: bool,
    pub grouping: &'a str,
    pub sign_display: &'a str,
}

pub trait NumberProvider: Send + Sync {
    fn format(&self, request: NumberRequest<'_>) -> Option<Parts>;

    /// V8 js-number-format.cc:315-326,1339-1359. A provider with currency
    /// field data supplies both the default precision and the formatted
    /// parts. Other providers keep reporting this style as unsupported.
    fn currency_digits(&self, _code: &str) -> Option<u8> {
        None
    }

    fn format_currency(
        &self,
        _request: NumberRequest<'_>,
        _code: &str,
        _display: &str,
        _sign: &str,
    ) -> Option<Parts> {
        None
    }
}

pub struct IcuNumberProvider;
impl NumberProvider for IcuNumberProvider {
    fn format(&self, r: NumberRequest<'_>) -> Option<Parts> {
        use icu_decimal::{
            input::FloatPrecision, options::CompactDecimalFormatterOptions,
            CompactDecimalFormatter, DecimalFormatter,
        };
        let locale = r.locale.parse::<Locale>().ok()?;
        let NumberRequest {
            style,
            notation,
            compact_display,
            digits,
            compact_default,
            ..
        } = r;
        let grouping = grouping(r.grouping);
        let signs = sign_display(r.sign_display);
        let mut value = Decimal::try_from_f64(r.value, FloatPrecision::RoundTrip).ok()?;
        if style == "percent" {
            value.absolute.multiply_pow10(2);
        }
        let result = if notation == "compact" {
            // JSNumberFormat compact notation: ICU's CompactDecimalFormat picks
            // the power of ten from the locale's compact patterns; rounding is
            // ECMA-402's (default: morePrecision of 0 fraction / 2 significant
            // digits, half-expand), applied to the scaled significand.
            let options: CompactDecimalFormatterOptions = grouping.into();
            let formatter = if compact_display == "long" {
                CompactDecimalFormatter::try_new_long(locale.clone().into(), options)
            } else {
                CompactDecimalFormatter::try_new_short(locale.clone().into(), options)
            }
            .ok()?;
            value.apply_sign_display(signs);
            let mut magnitude = value.absolute.nonzero_magnitude_start();
            let (significand, exponent) = loop {
                let exponent = formatter.compact_exponent_for_magnitude(magnitude);
                let mut significand = value.clone();
                significand.absolute.multiply_pow10(-i16::from(exponent));
                if compact_default {
                    let leading = significand.absolute.nonzero_magnitude_start();
                    significand.round_with_mode((leading - 1).min(0), HALF_EXPAND);
                    significand.absolute.trim_end();
                } else {
                    digits.apply(&mut significand);
                }
                let rounded = significand.absolute.nonzero_magnitude_start() + i16::from(exponent);
                if !significand.absolute.is_zero()
                    && rounded > magnitude
                    && formatter.compact_exponent_for_magnitude(rounded) != exponent
                {
                    magnitude = rounded;
                    continue;
                }
                break (significand, exponent);
            };
            formatter
                .format_with_exponent(&significand, exponent)
                .map_err(|_| fmt::Error)
                .and_then(|formatted| {
                    flatten(&formatted, |parts| match innermost(parts) {
                        "literal" => "compact",
                        kind => kind,
                    })
                })
                .map(|parts| {
                    // The compact pattern's text is the compact part; the spaces
                    // around it stay literal, as in ICU's field positions.
                    let mut split = Parts::new();
                    for (kind, value) in parts {
                        if kind != "compact" {
                            split.push((kind, value));
                            continue;
                        }
                        let core = value.trim_matches(|c: char| {
                            c.is_whitespace() || c == '\u{200F}' || c == '\u{200E}'
                        });
                        let start = value.find(core).unwrap_or(0);
                        let (before, rest) = value.split_at(start);
                        let (core, after) = rest.split_at(core.len());
                        for (kind, text) in
                            [("literal", before), ("compact", core), ("literal", after)]
                        {
                            if !text.is_empty() {
                                split.push((kind, text.to_owned()));
                            }
                        }
                    }
                    split
                })
        } else if style == "percent" {
            use icu_experimental::dimension::percent::{
                formatter::PercentFormatter,
                options::{Display, PercentFormatterOptions},
            };
            digits.apply(&mut value);
            let zero = value.absolute.is_zero();
            let mut options = PercentFormatterOptions::default();
            options.display = match signs {
                SignDisplay::Always => Display::ExplicitSign,
                SignDisplay::ExceptZero if !zero => Display::ExplicitSign,
                _ => Display::Standard,
            };
            if matches!(signs, SignDisplay::Never)
                || (zero && matches!(signs, SignDisplay::ExceptZero | SignDisplay::Negative))
            {
                value.sign = fixed_decimal::Sign::None;
            }
            let decimal = DecimalFormatter::try_new(locale.clone().into(), grouping.into()).ok()?;
            let mut absolute = value.clone();
            absolute.sign = fixed_decimal::Sign::None;
            let number_parts = flatten(&decimal.format(&absolute), innermost);
            let formatter = PercentFormatter::try_new_with_decimal_formatter(
                locale.clone().into(),
                decimal,
                options,
            )
            .ok()?;
            let whole = formatter.format(&value).write_to_string().into_owned();
            number_parts.map(|number_parts| {
                let digits: String = number_parts.iter().map(|(_, part)| part.as_str()).collect();
                let Some(at) = whole.find(&digits) else {
                    return vec![("literal", whole.clone())];
                };
                let mut parts = Parts::new();
                affix_parts(&mut parts, &whole[..at]);
                parts.extend(number_parts);
                affix_parts(&mut parts, &whole[at + digits.len()..]);
                parts
            })
        } else {
            digits.apply(&mut value);
            value.apply_sign_display(signs);
            let formatter =
                DecimalFormatter::try_new(locale.clone().into(), grouping.into()).ok()?;
            flatten(&formatter.format(&value), innermost)
        };
        result.ok()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PluralRequest<'a> {
    pub locale: &'a str,
    pub ordinal: bool,
    pub minimum_fraction: i16,
    pub maximum_fraction: i16,
}

pub trait PluralRulesProvider: Send + Sync {
    fn categories(&self, locale: &str, ordinal: bool) -> Option<Vec<String>>;
    fn select(&self, request: PluralRequest<'_>, value: f64) -> Option<String>;
}

pub struct IcuPluralRulesProvider;

fn plural_rules(tag: &str, ordinal: bool) -> Option<icu_plurals::PluralRules> {
    let locale = tag.parse::<Locale>().ok()?;
    if ordinal {
        icu_plurals::PluralRules::try_new_ordinal(locale.into())
    } else {
        icu_plurals::PluralRules::try_new_cardinal(locale.into())
    }
    .ok()
}

impl PluralRulesProvider for IcuPluralRulesProvider {
    fn categories(&self, locale: &str, ordinal: bool) -> Option<Vec<String>> {
        Some(
            plural_rules(locale, ordinal)?
                .categories()
                .map(|c| format!("{c:?}").to_ascii_lowercase())
                .collect(),
        )
    }

    fn select(&self, r: PluralRequest<'_>, value: f64) -> Option<String> {
        let rules = plural_rules(r.locale, r.ordinal)?;
        if !value.is_finite() {
            return Some("other".into());
        }
        let mut decimal =
            Decimal::try_from_f64(value.abs(), fixed_decimal::FloatPrecision::RoundTrip).ok()?;
        decimal.round_with_mode(-r.maximum_fraction, HALF_EXPAND);
        decimal.trim_end();
        decimal.pad_end(-r.minimum_fraction);
        let operands: icu_plurals::PluralOperands = (&decimal).into();
        Some(format!("{:?}", rules.category_for(operands)).to_ascii_lowercase())
    }
}
