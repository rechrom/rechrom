//! V8 js-date-time-format.cc delegates resolved fields and locale data to ICU.
//! The caller resolves IANA transitions and optional display names separately.
use super::parts::{flatten, Parts};
use icu_locale_core::Locale;
use writeable::Part;

#[derive(Debug, Clone, Copy)]
pub struct DateTimeRequest<'a> {
    pub locale: &'a str,
    pub epoch_ms: i64,
    pub offset_seconds: i32,
    /// ICU semantic skeleton in y, m, d, e (weekday) order.
    pub fields: &'a str,
    /// Short, medium or long (0..=2).
    pub length: u8,
    /// None, hour, minute, second, then one to three fractional digits.
    pub precision: u8,
    /// Full, auto or with era (0..=2).
    pub year_style: u8,
    /// ICU MM and dd field widths, independent of each other and the year.
    pub two_digit_month: bool,
    pub two_digit_day: bool,
    /// ICU hh, HH, kk or KK. The locale selects the hour cycle.
    pub two_digit_hour: bool,
    /// Include a short or long localized offset when requested.
    pub long_offset: Option<bool>,
}

pub trait DateTimeProvider: Send + Sync {
    fn supports_locale(&self, locale: &str) -> bool;
    fn format(&self, request: DateTimeRequest<'_>) -> Option<Parts>;
}

pub struct IcuDateTimeProvider;
impl DateTimeProvider for IcuDateTimeProvider {
    fn supports_locale(&self, tag: &str) -> bool {
        let Ok(locale) = tag.parse::<Locale>() else {
            return false;
        };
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
        result.is_ok_and(|r| r.metadata.locale.is_none_or(|l| !l.is_unknown()))
    }
    fn format(&self, request: DateTimeRequest<'_>) -> Option<Parts> {
        use icu_datetime::{
            fieldsets::builder::{DateFields, FieldSetBuilder, ZoneStyle},
            input::{UtcOffset, ZonedDateTime},
            options::{Alignment, Length, SubsecondDigits, TimePrecision, YearStyle},
            DateTimeFormatter,
        };
        let locale = request.locale.parse::<Locale>().ok()?;
        let DateTimeRequest {
            epoch_ms,
            offset_seconds,
            fields,
            ..
        } = request;
        let offset = UtcOffset::try_from_seconds(offset_seconds).unwrap_or(UtcOffset::zero());
        let local =
            ZonedDateTime::<icu_calendar::Iso, UtcOffset>::from_epoch_milliseconds_and_utc_offset(
                epoch_ms, offset,
            );
        // Keep ICU's locale-dependent field order, literals and GMT formatting.
        // A name provider supplies only the name, never the zone's offset.
        let input = ZonedDateTime {
            date: local.date,
            time: local.time,
            zone: icu_time::TimeZone::UNKNOWN
                .with_offset(Some(offset))
                .with_zone_name_timestamp(icu_time::zone::ZoneNameTimestamp::from_epoch_seconds(
                    epoch_ms.div_euclid(1000),
                )),
        };
        let mut builder = FieldSetBuilder::new();
        builder.date_fields = match fields {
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
            _ => return None,
        };
        let length = match request.length {
            0 => Length::Short,
            1 => Length::Medium,
            _ => Length::Long,
        };
        builder.year_style = if fields.contains('y') {
            Some(match request.year_style {
                1 => YearStyle::Auto,
                2 => YearStyle::WithEra,
                _ => YearStyle::Full,
            })
        } else {
            None
        };
        builder.time_precision = match request.precision {
            1 => Some(TimePrecision::Hour),
            2 => Some(TimePrecision::Minute),
            3 => Some(TimePrecision::Second),
            n @ 4..=6 => SubsecondDigits::try_from_int(n - 3).map(TimePrecision::Subsecond),
            _ => None,
        };
        builder.zone_style = request.long_offset.map(|long| {
            if long {
                ZoneStyle::LocalizedOffsetLong
            } else {
                ZoneStyle::LocalizedOffsetShort
            }
        });
        if builder.date_fields.is_some() || builder.time_precision.is_some() {
            builder.length = Some(length);
        }
        let render = |builder: FieldSetBuilder| {
            let formatter = DateTimeFormatter::try_new_unstable(
                &super::offset_data::OffsetData,
                locale.clone().into(),
                builder.build_composite().ok()?,
            )
            .ok()?;
            flatten(&formatter.format(&input), datetime_field).ok()
        };
        if !request.two_digit_month && !request.two_digit_day && !request.two_digit_hour {
            return render(builder);
        }
        // ICU4X alignment covers all numeric fields. When only a subset
        // needs two digits, use ICU's localized column values for just
        // those fields and keep the surrounding pattern (including time).
        let mut column = builder.clone();
        column.alignment = Some(Alignment::Column);
        let padded = render(column)?;
        if (request.precision == 0 || request.two_digit_hour)
            && (!fields.contains('m') || request.two_digit_month)
            && (!fields.contains('d') || request.two_digit_day)
        {
            return Some(padded);
        }
        let mut parts = render(builder)?;
        for (kind, value) in &mut parts {
            if (*kind == "month" && request.two_digit_month)
                || (*kind == "day" && request.two_digit_day)
                || (*kind == "hour" && request.two_digit_hour)
            {
                value.clone_from(&padded.iter().find(|(field, _)| field == kind)?.1);
            }
        }
        Some(parts)
    }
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
