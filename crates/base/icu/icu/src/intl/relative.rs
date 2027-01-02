use super::parts::{flatten, innermost, Parts};
use fixed_decimal::{Decimal, SignedRoundingMode, UnsignedRoundingMode};
use icu_locale_core::Locale;

#[derive(Debug, Clone, Copy)]
pub struct RelativeTimeRequest<'a> {
    pub locale: &'a str,
    pub value: f64,
    /// Singular ECMA-402 unit and validated style, e.g. day and short.
    pub unit: &'a str,
    pub style: &'a str,
    pub auto: bool,
}

pub trait RelativeTimeProvider: Send + Sync {
    fn format(&self, request: RelativeTimeRequest<'_>) -> Option<Parts>;
}

pub struct IcuRelativeTimeProvider;
impl RelativeTimeProvider for IcuRelativeTimeProvider {
    fn format(&self, request: RelativeTimeRequest<'_>) -> Option<Parts> {
        const HALF_EXPAND: SignedRoundingMode =
            SignedRoundingMode::Unsigned(UnsignedRoundingMode::HalfExpand);
        let locale = request.locale.parse::<Locale>().ok()?;
        use icu_decimal::input::FloatPrecision;
        use icu_experimental::relativetime::{
            options::Numeric, RelativeTimeFormatter, RelativeTimeFormatterOptions,
        };
        // JSRelativeTimeFormat formats the value with the default NumberFormat
        // (maximumFractionDigits 3) before selecting the CLDR pattern.
        let mut value = Decimal::try_from_f64(request.value, FloatPrecision::RoundTrip).ok()?;
        value.round_with_mode(-3, HALF_EXPAND);
        value.absolute.trim_end();
        let unit = request.unit;
        let style = request.style;
        let mut options = RelativeTimeFormatterOptions::default();
        options.numeric = if request.auto {
            Numeric::Auto
        } else {
            Numeric::Always
        };
        let prefs = locale.into();
        macro_rules! select {
        ($($style:literal, $unit:literal => $constructor:ident;)*) => {
            match (style, unit) {
                $(($style, $unit) => RelativeTimeFormatter::$constructor(prefs, options),)*
                _ => return None,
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
    .ok()?;
        flatten(&formatter.format(value), innermost).ok()
    }
}
