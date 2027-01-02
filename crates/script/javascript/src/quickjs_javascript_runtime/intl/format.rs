//! ECMA-402 host operations. V8's js-number-format.cc, js-date-time-format.cc,
//! js-plural-rules.cc, js-collator.cc, js-relative-time-format.cc,
//! js-list-format.cc and js-display-names.cc likewise delegate locale data
//! and formatting to ICU. JavaScript owns option conversion/brand checks;
//! this module translates validated options to the context’s locale services.
use super::super::adapter::*;
use super::zone;
use icu::intl::{
    parts::Parts, CollationRequest, DateTimeRequest, DigitOptions, ListRequest, NumberRequest,
    PluralRequest, RelativeTimeRequest,
};
use icu::intl::{
    DisplayNameKind, DisplayNameStyle, IntlProvider, TimeZoneNameRequest, TimeZoneNameStyle,
    WordKind,
};
use unicode_segmentation::UnicodeSegmentation;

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
            two_digit_month: number(args, 9) != 0.0,
            two_digit_day: number(args, 10) != 0.0,
            two_digit_hour: number(args, 11) != 0.0,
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
    // CanonicalizeLocaleList has already validated each tag through
    // Intl.Locale. SupportedLocales is a lookup, not another parse with a
    // different locale grammar (V8 intl-objects.cc:872-943).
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
        "currency-digits" => {
            return Ok(match intl.number.currency_digits(&tag) {
                Some(digits) => Value::Int(i32::from(digits)),
                None => Value::Undefined,
            });
        }
        "number" => {
            let request = NumberRequest {
                locale: &tag,
                value: number(args, 2),
                style: &text(ctx, args, 3)?,
                notation: &text(ctx, args, 4)?,
                compact_display: &text(ctx, args, 5)?,
                digits: DigitOptions {
                    minimum_integer: number(args, 6) as i16,
                    minimum_fraction: number(args, 7) as i16,
                    maximum_fraction: number(args, 8) as i16,
                    minimum_significant: number(args, 9) as i16,
                    maximum_significant: number(args, 10) as i16,
                },
                compact_default: number(args, 11) != 0.0,
                grouping: &text(ctx, args, 12)?,
                sign_display: &text(ctx, args, 13)?,
            };
            let parts = if request.style == "currency" {
                intl.number.format_currency(
                    request,
                    &text(ctx, args, 15)?,
                    &text(ctx, args, 16)?,
                    &text(ctx, args, 17)?,
                )
            } else {
                intl.number.format(request)
            }
            .ok_or_else(|| ctx.range_error("Unsupported number format"))?;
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
            let ordinal = number(args, 3) == 1.0;
            let output = if operation == "categories" {
                intl.plural_rules
                    .categories(&tag, ordinal)
                    .map(|names| names.join(","))
            } else {
                intl.plural_rules.select(
                    PluralRequest {
                        locale: &tag,
                        ordinal,
                        minimum_fraction: number(args, 4) as i16,
                        maximum_fraction: number(args, 5) as i16,
                    },
                    number(args, 2),
                )
            }
            .ok_or_else(|| ctx.range_error("Unsupported plural locale"))?;
            return Ok(Value::Str(ctx.intern(&output)));
        }
        "date" => {
            let parts = format_date(intl, &tag, args, ctx)?;
            (parts, want_parts(12))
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
            let mut items = Vec::with_capacity(args.len().saturating_sub(5));
            for index in 5..args.len() {
                items.push(text(ctx, args, index)?);
            }
            let parts = intl
                .list
                .format(ListRequest {
                    locale: &tag,
                    kind: &text(ctx, args, 2)?,
                    style: &text(ctx, args, 3)?,
                    items: &items,
                })
                .ok_or_else(|| ctx.range_error("Unsupported list format"))?;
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
        Service(provider),
        vec![],
        "intl",
        11,
    ));
    let default_time_zone = Value::Str(ctx.intern(default_time_zone));
    let factory = ctx.eval(include_str!("format.js"))?;
    ctx.call(factory, Value::Undefined, &[service, default_time_zone])?;
    Ok(())
}
