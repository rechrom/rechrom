//! ECMA-402 host operations. V8's js-number-format.cc, js-date-time-format.cc,
//! js-plural-rules.cc, js-collator.cc, js-relative-time-format.cc,
//! js-list-format.cc and js-display-names.cc likewise delegate locale data
//! and formatting to ICU. JavaScript owns option conversion/brand checks;
//! this module translates validated options to the context’s locale services.
use super::super::adapter::*;
use super::zone;
use fixed_decimal::{Decimal, SignDisplay, SignedRoundingMode, UnsignedRoundingMode};
use icu::intl::{
    parts::{flatten, innermost, Parts},
    CollationRequest, DateTimeRequest, RelativeTimeRequest,
};
use icu::intl::{
    DisplayNameKind, DisplayNameStyle, IntlProvider, TimeZoneNameRequest, TimeZoneNameStyle,
    WordKind,
};
use icu_locale::Locale;
use std::fmt;
use unicode_segmentation::UnicodeSegmentation;
use writeable::Writeable;

fn text(ctx: &mut Context, args: &[Value], index: usize) -> JsResult<String> {
    ctx.to_rust_string(args.get(index).unwrap_or(&Value::Undefined))
}
fn number(args: &[Value], index: usize) -> f64 {
    args.get(index).and_then(Value::as_f64).unwrap_or(0.0)
}

fn parts_array(ctx: &mut Context, parts: &[(&'static str, String)]) -> JsResult<Value> {
    let array = ctx.try_new_array()?;
    for (index, (kind, text)) in parts.iter().enumerate() {
        let object = ctx.try_new_object()?;
        let kind = Value::Str(ctx.intern(kind));
        let value = Value::Str(ctx.intern(text));
        ctx.define_data_value(&object, "type", kind, PropFlags::C_W_E)?;
        ctx.define_data_value(&object, "value", value, PropFlags::C_W_E)?;
        if !ctx.define_own(
            &array,
            PropKey::Index(index as u32),
            Property::data(Value::Object(object), PropFlags::C_W_E),
        ) {
            return Err(ctx.type_error("Failed to create Intl parts"));
        }
    }
    Ok(Value::Object(array))
}

fn joined(parts: &Parts) -> String {
    parts.iter().map(|(_, text)| text.as_str()).collect()
}

// JSSegmenter::New and JSSegments::Create in V8 clone an ICU break iterator
// and expose its UTF-16 boundaries to JavaScript. QuickJS strings are UTF-8,
// so the host service translates ICU4X byte boundaries back to JS code units.
fn utf16_index(input: &str, byte_index: usize) -> usize {
    input[..byte_index].encode_utf16().count()
}

fn encode_boundaries(input: &str, boundaries: impl Iterator<Item = usize>) -> String {
    let mut result = Vec::new();
    let mut boundaries = boundaries.peekable();
    while let Some(start) = boundaries.next() {
        if boundaries.peek().is_some() {
            result.push(utf16_index(input, start).to_string());
        }
    }
    result.join(",")
}

fn segment(
    intl: &IntlProvider,
    locale: &str,
    input: &str,
    granularity: &str,
) -> Result<String, &'static str> {
    match granularity {
        "grapheme" => Ok(encode_boundaries(
            input,
            input
                .grapheme_indices(true)
                .map(|(index, _)| index)
                .chain(std::iter::once(input.len())),
        )),
        "word" => {
            let mut result = Vec::new();
            let input: Vec<u16> = input.encode_utf16().collect();
            let mut start = 0;
            intl.word_break.segments(locale, &input, &mut |end, kind| {
                result.push(format!("{start}:{}", u8::from(kind != WordKind::None)));
                start = end;
            });
            Ok(result.join(","))
        }
        "sentence" => Ok(encode_boundaries(
            input,
            input
                .split_sentence_bound_indices()
                .map(|(index, _)| index)
                .chain(std::iter::once(input.len())),
        )),
        _ => Err("granularity"),
    }
}

const HALF_EXPAND: SignedRoundingMode =
    SignedRoundingMode::Unsigned(UnsignedRoundingMode::HalfExpand);

/// ECMA-402 SetNumberFormatDigitOptions results, as ICU's
/// number::Precision built by JSNumberFormat::SetDigitOptionsToFormatter.
struct DigitOptions {
    minimum_integer: i16,
    minimum_fraction: i16,
    maximum_fraction: i16,
    /// 0 when significant-digit rounding is not selected.
    minimum_significant: i16,
    maximum_significant: i16,
}

impl DigitOptions {
    fn read(args: &[Value], first: usize) -> Self {
        Self {
            minimum_integer: number(args, first) as i16,
            minimum_fraction: number(args, first + 1) as i16,
            maximum_fraction: number(args, first + 2) as i16,
            minimum_significant: number(args, first + 3) as i16,
            maximum_significant: number(args, first + 4) as i16,
        }
    }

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

fn format_number(locale: &Locale, args: &[Value], ctx: &mut Context) -> JsResult<Parts> {
    use icu_decimal::{
        input::FloatPrecision, options::CompactDecimalFormatterOptions, CompactDecimalFormatter,
        DecimalFormatter,
    };
    let style = text(ctx, args, 3)?;
    let notation = text(ctx, args, 4)?;
    let compact_display = text(ctx, args, 5)?;
    let digits = DigitOptions::read(args, 6);
    let default_digits = number(args, 11) != 0.0;
    let grouping = grouping(&text(ctx, args, 12)?);
    let signs = sign_display(&text(ctx, args, 13)?);
    let mut value = Decimal::try_from_f64(number(args, 2), FloatPrecision::RoundTrip)
        .map_err(|_| ctx.range_error("Non-finite number"))?;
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
        .map_err(|_| ctx.range_error("Unsupported compact locale"))?;
        value.apply_sign_display(signs);
        let mut magnitude = value.absolute.nonzero_magnitude_start();
        let (significand, exponent) = loop {
            let exponent = formatter.compact_exponent_for_magnitude(magnitude);
            let mut significand = value.clone();
            significand.absolute.multiply_pow10(-i16::from(exponent));
            if default_digits {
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
                    for (kind, text) in [("literal", before), ("compact", core), ("literal", after)]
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
        let decimal = DecimalFormatter::try_new(locale.clone().into(), grouping.into())
            .map_err(|_| ctx.range_error("Unsupported numbering system"))?;
        let mut absolute = value.clone();
        absolute.sign = fixed_decimal::Sign::None;
        let number_parts = flatten(&decimal.format(&absolute), innermost);
        let formatter = PercentFormatter::try_new_with_decimal_formatter(
            locale.clone().into(),
            decimal,
            options,
        )
        .map_err(|_| ctx.range_error("Unsupported percent locale"))?;
        let whole = formatter.format(&value).write_to_string().into_owned();
        number_parts.map(|number_parts| {
            let digits = joined(&number_parts);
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
        let formatter = DecimalFormatter::try_new(locale.clone().into(), grouping.into())
            .map_err(|_| ctx.range_error("Unsupported numbering system"))?;
        flatten(&formatter.format(&value), innermost)
    };
    result.map_err(|_| ctx.type_error("Failed to format number"))
}

fn format_date(
    intl: &IntlProvider,
    tag: &str,
    args: &[Value],
    ctx: &mut Context,
) -> JsResult<Parts> {
    let epoch_ms = number(args, 2) as i64;
    let zone_id = text(ctx, args, 3)?;
    let fields = text(ctx, args, 4)?;
    let offset_seconds = zone::OffsetSeconds(intl.time_zone_offset.as_ref(), &zone_id, epoch_ms)
        .filter(|seconds| seconds.unsigned_abs() < 86_400)
        .ok_or_else(|| ctx.range_error("Unsupported time zone offset"))?;
    let style = number(args, 8) as u8;
    let name_style = match style {
        1 => Some(TimeZoneNameStyle::Short),
        2 => Some(TimeZoneNameStyle::Long),
        5 => Some(TimeZoneNameStyle::ShortGeneric),
        6 => Some(TimeZoneNameStyle::LongGeneric),
        _ => None,
    };
    let mut parts = intl
        .date_time
        .format(DateTimeRequest {
            locale: tag,
            epoch_ms,
            offset_seconds,
            fields: &fields,
            length: number(args, 5) as u8,
            precision: number(args, 6) as u8,
            year_style: number(args, 7) as u8,
            long_offset: (style != 0).then_some(style % 2 == 0),
        })
        .ok_or_else(|| ctx.range_error("Unsupported date format"))?;
    if let Some(style) = name_style {
        if let Some(name) = intl.time_zone_names.name(TimeZoneNameRequest {
            locale: tag,
            zone: &zone_id,
            epoch_ms,
            offset_seconds,
            style,
        }) {
            if let Some((_, field)) = parts.iter_mut().find(|(kind, _)| *kind == "timeZoneName") {
                *field = name;
            }
        }
    }
    Ok(parts)
}

fn format_list(locale: Locale, args: &[Value], ctx: &mut Context) -> JsResult<Parts> {
    use icu_list::{
        options::{ListFormatterOptions, ListLength},
        ListFormatter,
    };
    let kind = text(ctx, args, 2)?;
    let style = text(ctx, args, 3)?;
    let mut items = Vec::new();
    for index in 5..args.len() {
        items.push(text(ctx, args, index)?);
    }
    let options = ListFormatterOptions::default().with_length(match style.as_str() {
        "short" => ListLength::Short,
        "narrow" => ListLength::Narrow,
        _ => ListLength::Wide,
    });
    let formatter = match kind.as_str() {
        "disjunction" => ListFormatter::try_new_or(locale.into(), options),
        "unit" => ListFormatter::try_new_unit(locale.into(), options),
        _ => ListFormatter::try_new_and(locale.into(), options),
    }
    .map_err(|_| ctx.range_error("Unsupported list locale"))?;
    flatten(
        &formatter.format(items.iter().map(String::as_str)),
        innermost,
    )
    .map_err(|_| ctx.type_error("Failed to format list"))
}

fn display_name(
    intl: &IntlProvider,
    locale: &str,
    args: &[Value],
    ctx: &mut Context,
) -> JsResult<Option<String>> {
    let kind = match text(ctx, args, 2)?.as_str() {
        "region" => DisplayNameKind::Region,
        "script" => DisplayNameKind::Script,
        "language" => DisplayNameKind::Language {
            dialect: text(ctx, args, 5)? != "standard",
        },
        "currency" => DisplayNameKind::Currency,
        "calendar" => DisplayNameKind::Calendar,
        "dateTimeField" => DisplayNameKind::DateTimeField,
        _ => return Ok(None),
    };
    let code = text(ctx, args, 3)?;
    let style = match text(ctx, args, 4)?.as_str() {
        "short" => DisplayNameStyle::Short,
        "narrow" => DisplayNameStyle::Narrow,
        _ => DisplayNameStyle::Long,
    };
    Ok(intl.display_names.name(locale, kind, &code, style))
}

struct Service(std::sync::Arc<IntlProvider>);

impl HostCallable for Service {
    fn call(
        &self,
        ctx: &mut Context,
        _: &Value,
        args: &[Value],
        _: &[Value],
        _: &Value,
    ) -> JsResult<Value> {
        service(&self.0, ctx, args)
    }
}

fn service(intl: &IntlProvider, ctx: &mut Context, args: &[Value]) -> JsResult<Value> {
    let operation = text(ctx, args, 0)?;
    // Locale-independent time zone services.
    match operation.as_str() {
        "zone" => {
            let name = text(ctx, args, 1)?;
            return Ok(match zone::Canonicalize(&name) {
                Some(id) => Value::Str(ctx.intern(&id)),
                None => Value::Undefined,
            });
        }
        "zones" => {
            let zones = zone::Supported().join(",");
            return Ok(Value::Str(ctx.intern(&zones)));
        }
        _ => {}
    }
    let tag = text(ctx, args, 1)?;
    let locale: Locale = tag
        .parse()
        .map_err(|_| ctx.range_error("Invalid language tag"))?;
    let want_parts = |index: usize| number(args, index) != 0.0;
    let parts = match operation.as_str() {
        "segment" => {
            let input = text(ctx, args, 2)?;
            let granularity = text(ctx, args, 3)?;
            let output = segment(intl, &tag, &input, &granularity)
                .map_err(|_| ctx.range_error("Unsupported segmenter options"))?;
            return Ok(Value::Str(ctx.intern(&output)));
        }
        "supported" => return Ok(Value::Bool(intl.date_time.supports_locale(&tag))),
        "number" => {
            let parts = format_number(&locale, args, ctx)?;
            (parts, want_parts(14))
        }
        "special-number" => {
            let output = match text(ctx, args, 2)?.as_str() {
                "NaN" => "NaN",
                "-Infinity" => "-∞",
                _ => "∞",
            };
            return Ok(Value::Str(ctx.intern(output)));
        }
        "plural" | "categories" => {
            use icu_plurals::{PluralOperands, PluralRules};
            let rules = if number(args, 3) == 1.0 {
                PluralRules::try_new_ordinal(locale.into())
            } else {
                PluralRules::try_new_cardinal(locale.into())
            }
            .map_err(|_| ctx.range_error("Unsupported plural locale"))?;
            let output = if operation == "categories" {
                rules
                    .categories()
                    .map(|c| format!("{c:?}").to_ascii_lowercase())
                    .collect::<Vec<_>>()
                    .join(",")
            } else if !number(args, 2).is_finite() {
                "other".into()
            } else {
                let mut decimal = Decimal::try_from_f64(
                    number(args, 2).abs(),
                    fixed_decimal::FloatPrecision::RoundTrip,
                )
                .map_err(|_| ctx.range_error("Invalid plural operand"))?;
                decimal.round_with_mode(-(number(args, 5) as i16), HALF_EXPAND);
                decimal.trim_end();
                decimal.pad_end(-(number(args, 4) as i16));
                let operands: PluralOperands = (&decimal).into();
                format!("{:?}", rules.category_for(operands)).to_ascii_lowercase()
            };
            return Ok(Value::Str(ctx.intern(&output)));
        }
        "date" => {
            let parts = format_date(intl, &tag, args, ctx)?;
            (parts, want_parts(9))
        }
        "relative" => {
            let parts = intl
                .relative_time
                .format(RelativeTimeRequest {
                    locale: &tag,
                    value: number(args, 2),
                    unit: &text(ctx, args, 3)?,
                    style: &text(ctx, args, 4)?,
                    auto: number(args, 5) != 0.0,
                })
                .ok_or_else(|| ctx.range_error("Unsupported relative time format"))?;
            (parts, want_parts(6))
        }
        "list" => {
            let parts = format_list(locale, args, ctx)?;
            (parts, want_parts(4))
        }
        "collate" => {
            let order = intl
                .collation
                .compare(CollationRequest {
                    locale: &tag,
                    left: &text(ctx, args, 2)?,
                    right: &text(ctx, args, 3)?,
                    sensitivity: number(args, 4) as u8,
                    ignore_punctuation: number(args, 5) != 0.0,
                })
                .ok_or_else(|| ctx.range_error("Unsupported collation locale"))?;
            return Ok(Value::Int(order as i32));
        }
        "display" => {
            return Ok(match display_name(intl, &tag, args, ctx)? {
                Some(name) => Value::Str(ctx.intern(&name)),
                None => Value::Undefined,
            });
        }
        _ => return Err(ctx.type_error("Invalid Intl operation")),
    };
    let (parts, as_parts) = parts;
    if as_parts {
        return parts_array(ctx, &parts);
    }
    Ok(Value::Str(ctx.intern(&joined(&parts))))
}

pub(super) fn install(
    ctx: &mut Context,
    default_time_zone: &str,
    provider: std::sync::Arc<IntlProvider>,
) -> JsResult<()> {
    let service = Value::Object(ctx.new_host_function(
        std::rc::Rc::new(Service(provider)),
        vec![],
        "intl",
        11,
    ));
    let default_time_zone = Value::Str(ctx.intern(default_time_zone));
    let factory = ctx.eval(include_str!("format.js"))?;
    ctx.call(factory, Value::Undefined, &[service, default_time_zone])?;
    Ok(())
}
