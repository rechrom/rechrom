//! ECMA-402 host operations. V8's js-number-format.cc, js-date-time-format.cc,
//! js-plural-rules.cc, js-collator.cc, js-relative-time-format.cc,
//! js-list-format.cc and js-display-names.cc likewise delegate locale data
//! and formatting to ICU. JavaScript owns option conversion/brand checks;
//! this module owns ICU (ICU4X) calls.
use super::super::adapter::*;
use super::zone;
use fixed_decimal::{Decimal, SignDisplay, SignedRoundingMode, UnsignedRoundingMode};
use icu_locale::Locale;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use unicode_segmentation::UnicodeSegmentation;
use writeable::{Part, PartsWrite, Writeable};

fn text(ctx: &mut Context, args: &[Value], index: usize) -> JsResult<String> {
    ctx.to_rust_string(args.get(index).unwrap_or(&Value::Undefined))
}
fn number(args: &[Value], index: usize) -> f64 {
    args.get(index).and_then(Value::as_f64).unwrap_or(0.0)
}

struct PartsWriter {
    text: String,
    regions: Vec<(usize, usize, Part)>,
}

impl fmt::Write for PartsWriter {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.text.push_str(text);
        Ok(())
    }

    fn write_char(&mut self, character: char) -> fmt::Result {
        self.text.push(character);
        Ok(())
    }
}

impl PartsWrite for PartsWriter {
    type SubPartsWrite = Self;

    fn with_part(
        &mut self,
        part: Part,
        mut write: impl FnMut(&mut Self::SubPartsWrite) -> fmt::Result,
    ) -> fmt::Result {
        let start = self.text.len();
        write(self)?;
        let end = self.text.len();
        if start < end {
            self.regions.push((start, end, part));
        }
        Ok(())
    }
}

type Parts = Vec<(&'static str, String)>;

// V8's js-number-format.cc FlattenRegionsToParts gives the most specific ICU
// field priority over an enclosing one. ICU4X exposes the same nested field
// regions through Writeable::write_to_parts; `select` picks the ECMA-402
// type of each flat segment from the regions enclosing it, innermost first.
fn flatten(
    formatted: &impl Writeable,
    select: impl Fn(&[Part]) -> &'static str,
) -> Result<Parts, fmt::Error> {
    let mut writer = PartsWriter {
        text: String::new(),
        regions: Vec::new(),
    };
    formatted.write_to_parts(&mut writer)?;
    let mut boundaries = vec![0, writer.text.len()];
    for (start, end, _) in &writer.regions {
        boundaries.push(*start);
        boundaries.push(*end);
    }
    boundaries.sort_unstable();
    boundaries.dedup();
    let mut parts: Parts = Vec::new();
    for window in boundaries.windows(2) {
        let [start, end] = [window[0], window[1]];
        if start == end {
            continue;
        }
        let mut enclosing: Vec<&(usize, usize, Part)> = writer
            .regions
            .iter()
            .filter(|(region_start, region_end, _)| *region_start <= start && end <= *region_end)
            .collect();
        enclosing.sort_by_key(|(region_start, region_end, _)| region_end - region_start);
        let enclosing: Vec<Part> = enclosing.into_iter().map(|(_, _, part)| *part).collect();
        let kind = select(&enclosing);
        let value = &writer.text[start..end];
        match parts.last_mut() {
            Some((last, text)) if *last == kind && kind == "literal" => text.push_str(value),
            _ => parts.push((kind, value.to_owned())),
        }
    }
    Ok(parts)
}

fn innermost(parts: &[Part]) -> &'static str {
    parts.first().map_or("literal", |part| part.value)
}

// JSDateTimeFormat::FormatToParts (js-date-time-format.cc) reports ICU date
// fields; ICU4X nests decimal digits inside them. The decimal separator and
// fraction inside the second field are ECMA-402's literal and
// fractionalSecond.
fn datetime_field(parts: &[Part]) -> &'static str {
    let Some(field) = parts.iter().find(|part| part.category == "datetime") else {
        return "literal";
    };
    if field.value == "second" {
        match parts.first().map(|part| part.value) {
            Some("decimal") => return "literal",
            Some("fraction") => return "fractionalSecond",
            _ => {}
        }
    }
    match field.value {
        "extendedYear" => "year",
        value => value,
    }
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

fn segment(input: &str, granularity: &str) -> Result<String, &'static str> {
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
            for (start, value) in input.split_word_bound_indices() {
                result.push(format!(
                    "{}:{}",
                    utf16_index(input, start),
                    u8::from(value.unicode_words().next().is_some())
                ));
            }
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

const HALF_EXPAND: SignedRoundingMode = SignedRoundingMode::Unsigned(UnsignedRoundingMode::HalfExpand);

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
        input::FloatPrecision, options::CompactDecimalFormatterOptions,
        CompactDecimalFormatter, DecimalFormatter,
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
                    let core = value.trim_matches(|c: char| c.is_whitespace() || c == '\u{200F}' || c == '\u{200E}');
                    let start = value.find(core).unwrap_or(0);
                    let (before, rest) = value.split_at(start);
                    let (core, after) = rest.split_at(core.len());
                    for (kind, text) in [("literal", before), ("compact", core), ("literal", after)] {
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
        let formatter =
            PercentFormatter::try_new_with_decimal_formatter(locale.clone().into(), decimal, options)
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

fn format_date(locale: Locale, args: &[Value], ctx: &mut Context) -> JsResult<Parts> {
    use icu_datetime::{
        fieldsets::builder::{DateFields, FieldSetBuilder, ZoneStyle},
        input::{UtcOffset, ZonedDateTime},
        options::{Length, SubsecondDigits, TimePrecision, YearStyle},
        DateTimeFormatter,
    };
    use icu_time::zone::ZoneNameTimestamp;
    let epoch_ms = number(args, 2);
    let zone_id = text(ctx, args, 3)?;
    let fields = text(ctx, args, 4)?;
    let offset = UtcOffset::try_from_seconds(zone::OffsetSeconds(&zone_id, epoch_ms))
        .unwrap_or(UtcOffset::zero());
    let local = ZonedDateTime::<icu_calendar::Iso, UtcOffset>::from_epoch_milliseconds_and_utc_offset(
        epoch_ms as i64,
        offset,
    );
    let time_zone = zone::DisplayIdentity(&zone_id)
        .with_offset(Some(offset))
        .with_zone_name_timestamp(ZoneNameTimestamp::from_epoch_seconds(
            (epoch_ms as i64).div_euclid(1000),
        ));
    let input = ZonedDateTime {
        date: local.date,
        time: local.time,
        zone: time_zone,
    };
    let mut builder = FieldSetBuilder::new();
    builder.date_fields = match fields.as_str() {
        "y" => Some(DateFields::Y),
        "m" => Some(DateFields::M),
        "ym" => Some(DateFields::YM),
        "d" => Some(DateFields::D),
        "md" => Some(DateFields::MD),
        "ymd" => Some(DateFields::YMD),
        "e" => Some(DateFields::E),
        "de" => Some(DateFields::DE),
        "mde" => Some(DateFields::MDE),
        "ymde" => Some(DateFields::YMDE),
        // ICU's skeleton matcher drops a weekday it cannot place; the
        // semantic field sets have no year-weekday or month-weekday set.
        "ye" | "me" | "yme" => Some(DateFields::YMDE),
        "yde" => Some(DateFields::YMDE),
        "yd" => Some(DateFields::YMD),
        "" => None,
        _ => return Err(ctx.range_error("Unsupported date field combination")),
    };
    let length = match number(args, 5) as u8 {
        0 => Length::Short,
        1 => Length::Medium,
        _ => Length::Long,
    };
    builder.year_style = if fields.contains('y') {
        Some(match number(args, 7) as u8 {
            1 => YearStyle::Auto,
            2 => YearStyle::WithEra,
            _ => YearStyle::Full,
        })
    } else {
        None
    };
    builder.time_precision = match number(args, 6) as u8 {
        1 => Some(TimePrecision::Hour),
        2 => Some(TimePrecision::Minute),
        3 => Some(TimePrecision::Second),
        n @ 4..=6 => SubsecondDigits::try_from_int(n - 3).map(TimePrecision::Subsecond),
        _ => None,
    };
    builder.zone_style = match number(args, 8) as u8 {
        1 => Some(ZoneStyle::SpecificShort),
        2 => Some(ZoneStyle::SpecificLong),
        3 => Some(ZoneStyle::LocalizedOffsetShort),
        4 => Some(ZoneStyle::LocalizedOffsetLong),
        5 => Some(ZoneStyle::GenericShort),
        6 => Some(ZoneStyle::GenericLong),
        _ => None,
    };
    if builder.date_fields.is_some() || builder.time_precision.is_some() {
        builder.length = Some(length);
    }
    let fields = builder
        .build_composite()
        .map_err(|_| ctx.range_error("Invalid date fields"))?;
    let formatter = DateTimeFormatter::try_new(locale.into(), fields)
        .map_err(|_| ctx.range_error("Unsupported date locale"))?;
    flatten(&formatter.format(&input), datetime_field)
        .map_err(|_| ctx.type_error("Failed to format date"))
}

fn format_relative(locale: Locale, args: &[Value], ctx: &mut Context) -> JsResult<Parts> {
    use icu_decimal::input::FloatPrecision;
    use icu_experimental::relativetime::{
        options::Numeric, RelativeTimeFormatter, RelativeTimeFormatterOptions,
    };
    // JSRelativeTimeFormat formats the value with the default NumberFormat
    // (maximumFractionDigits 3) before selecting the CLDR pattern.
    let mut value = Decimal::try_from_f64(number(args, 2), FloatPrecision::RoundTrip)
        .map_err(|_| ctx.range_error("Invalid relative time value"))?;
    value.round_with_mode(-3, HALF_EXPAND);
    value.absolute.trim_end();
    let unit = text(ctx, args, 3)?;
    let style = text(ctx, args, 4)?;
    let mut options = RelativeTimeFormatterOptions::default();
    options.numeric = if number(args, 5) != 0.0 {
        Numeric::Auto
    } else {
        Numeric::Always
    };
    let prefs = locale.into();
    macro_rules! select {
        ($($style:literal, $unit:literal => $constructor:ident;)*) => {
            match (style.as_str(), unit.as_str()) {
                $(($style, $unit) => RelativeTimeFormatter::$constructor(prefs, options),)*
                _ => return Err(ctx.range_error("Invalid unit argument")),
            }
        };
    }
    let formatter = select! {
        "long", "second" => try_new_long_second; "long", "minute" => try_new_long_minute;
        "long", "hour" => try_new_long_hour; "long", "day" => try_new_long_day;
        "long", "week" => try_new_long_week; "long", "month" => try_new_long_month;
        "long", "quarter" => try_new_long_quarter; "long", "year" => try_new_long_year;
        "short", "second" => try_new_short_second; "short", "minute" => try_new_short_minute;
        "short", "hour" => try_new_short_hour; "short", "day" => try_new_short_day;
        "short", "week" => try_new_short_week; "short", "month" => try_new_short_month;
        "short", "quarter" => try_new_short_quarter; "short", "year" => try_new_short_year;
        "narrow", "second" => try_new_narrow_second; "narrow", "minute" => try_new_narrow_minute;
        "narrow", "hour" => try_new_narrow_hour; "narrow", "day" => try_new_narrow_day;
        "narrow", "week" => try_new_narrow_week; "narrow", "month" => try_new_narrow_month;
        "narrow", "quarter" => try_new_narrow_quarter; "narrow", "year" => try_new_narrow_year;
    }
    .map_err(|_| ctx.range_error("Unsupported relative time locale"))?;
    flatten(&formatter.format(value), innermost)
        .map_err(|_| ctx.type_error("Failed to format relative time"))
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
    flatten(&formatter.format(items.iter().map(String::as_str)), innermost)
        .map_err(|_| ctx.type_error("Failed to format list"))
}

// V8's Intl::CompareStrings with the icu::Collator JSCollator::New built:
// strength from sensitivity, UCOL_ALTERNATE_HANDLING shifted for
// ignorePunctuation, kn/kf through the locale's Unicode extensions.
fn collate(locale: Locale, args: &[Value], ctx: &mut Context) -> JsResult<Value> {
    use icu_collator::{
        options::{AlternateHandling, CaseLevel, CollatorOptions, Strength},
        CollatorBorrowed,
    };
    thread_local! {
        static COLLATORS: RefCell<HashMap<(String, u8, bool), CollatorBorrowed<'static>>> =
            RefCell::new(HashMap::new());
    }
    let left = text(ctx, args, 2)?;
    let right = text(ctx, args, 3)?;
    let sensitivity = number(args, 4) as u8;
    let ignore_punctuation = number(args, 5) != 0.0;
    let key = (locale.to_string(), sensitivity, ignore_punctuation);
    let ordering = COLLATORS.with(|collators| {
        let mut collators = collators.borrow_mut();
        if !collators.contains_key(&key) {
            let mut options = CollatorOptions::default();
            options.strength = Some(match sensitivity {
                0 | 3 => Strength::Primary,
                1 => Strength::Secondary,
                _ => Strength::Tertiary,
            });
            if sensitivity == 3 {
                options.case_level = Some(CaseLevel::On);
            }
            if ignore_punctuation {
                options.alternate_handling = Some(AlternateHandling::Shifted);
            }
            let collator = CollatorBorrowed::try_new(locale.into(), options).ok()?;
            collators.insert(key.clone(), collator);
        }
        collators.get(&key).map(|collator| collator.compare(&left, &right))
    });
    let ordering = ordering.ok_or_else(|| ctx.range_error("Unsupported collation locale"))?;
    Ok(Value::Int(ordering as i32))
}

fn display_name(locale: Locale, args: &[Value], ctx: &mut Context) -> JsResult<Option<String>> {
    use icu_experimental::displaynames::{
        multi::{LocaleDisplayNamesFormatter, RegionDisplayNames, ScriptDisplayNames},
        DisplayNamesOptions, Fallback, LanguageDisplay, Style,
    };
    let kind = text(ctx, args, 2)?;
    let code = text(ctx, args, 3)?;
    let mut options = DisplayNamesOptions::default();
    options.style = Some(match text(ctx, args, 4)?.as_str() {
        "short" => Style::Short,
        "narrow" => Style::Narrow,
        _ => Style::Long,
    });
    options.fallback = Fallback::None;
    options.language_display = if text(ctx, args, 5)? == "standard" {
        LanguageDisplay::Standard
    } else {
        LanguageDisplay::Dialect
    };
    let unsupported = |ctx: &mut Context| ctx.range_error("Unsupported display names locale");
    Ok(match kind.as_str() {
        "region" => {
            let Ok(region) = code.parse::<icu_locale::subtags::Region>() else {
                return Ok(None);
            };
            RegionDisplayNames::try_new(locale.into(), options)
                .map_err(|_| unsupported(ctx))?
                .of(region)
                .map(str::to_owned)
        }
        "script" => {
            let Ok(script) = code.parse::<icu_locale::subtags::Script>() else {
                return Ok(None);
            };
            ScriptDisplayNames::try_new(locale.into(), options)
                .map_err(|_| unsupported(ctx))?
                .of(script)
                .map(str::to_owned)
        }
        "language" => {
            let Ok(requested) = code.parse::<Locale>() else {
                return Ok(None);
            };
            let name = LocaleDisplayNamesFormatter::try_new(locale.into(), options)
                .map_err(|_| unsupported(ctx))?
                .of(&requested)
                .into_owned();
            // The formatter echoes the tag when CLDR has no name; that is
            // ECMA-402's "code" fallback, which JavaScript applies itself.
            (name != requested.to_string()).then_some(name)
        }
        // CLDR currency, calendar and date-field display names are not in
        // the ICU4X data this build bundles; JavaScript falls back to code.
        _ => None,
    })
}

fn service(ctx: &mut Context, _: &Value, args: &[Value], _: i32) -> JsResult<Value> {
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
            let output = segment(&input, &granularity)
                .map_err(|_| ctx.range_error("Unsupported segmenter options"))?;
            return Ok(Value::Str(ctx.intern(&output)));
        }
        "supported" => {
            use icu_datetime::provider::semantic_skeletons::DatetimePatternsDateGregorianV1;
            use icu_provider::prelude::*;
            let data_locale = locale.id.into();
            let result: Result<DataResponse<DatetimePatternsDateGregorianV1>, _> =
                icu_datetime::provider::Baked.load(DataRequest {
                    id: DataIdentifierBorrowed::for_marker_attributes_and_locale(
                        DataMarkerAttributes::from_str_or_panic("ym0d"),
                        &data_locale,
                    ),
                    ..Default::default()
                });
            return Ok(Value::Bool(
                result.is_ok_and(|r| r.metadata.locale.is_none_or(|l| !l.is_unknown())),
            ));
        }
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
            let parts = format_date(locale, args, ctx)?;
            (parts, want_parts(9))
        }
        "relative" => {
            let parts = format_relative(locale, args, ctx)?;
            (parts, want_parts(6))
        }
        "list" => {
            let parts = format_list(locale, args, ctx)?;
            (parts, want_parts(4))
        }
        "collate" => return collate(locale, args, ctx),
        "display" => {
            return Ok(match display_name(locale, args, ctx)? {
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

pub(super) fn install(ctx: &mut Context, default_time_zone: &str) -> JsResult<()> {
    let service = Value::Object(ctx.new_callback_function(service, "intl", 11, 0));
    let default_time_zone = Value::Str(ctx.intern(default_time_zone));
    let factory = ctx.eval(include_str!("format.js"))?;
    ctx.call(factory, Value::Undefined, &[service, default_time_zone])?;
    Ok(())
}
