//! Synchronous locale services supplied by the outer web worker. No DOM,
//! QuickJS values, callbacks or borrowed buffers cross worker boundaries.
use icu::intl::{parts::Parts, *};
use std::{cmp::Ordering, sync::Arc};

#[derive(Debug)]
struct WebIntl;

pub fn intl() -> IntlProvider {
    let host = Arc::new(WebIntl);
    IntlProvider {
        word_break: host.clone(),
        collation: host.clone(),
        locale: host.clone(),
        list: host.clone(),
        number: host.clone(),
        plural_rules: host.clone(),
        date_time: host.clone(),
        relative_time: host.clone(),
        display_names: host.clone(),
        time_zone_offset: host.clone(),
        time_zone_names: host,
    }
}

#[link(wasm_import_module = "intl")]
extern "C" {
    fn supported(tag: *const u8, n: usize) -> i32;
    fn words(tag: *const u8, n: usize, text: *const u16, len: usize, out: *mut u32) -> usize;
    fn compare(
        tag: *const u8,
        n: usize,
        left: *const u8,
        l: usize,
        right: *const u8,
        r: usize,
        sensitivity: u8,
        punctuation: bool,
    ) -> i32;
    fn locale_record(
        tag: *const u8,
        n: usize,
        operation: u8,
        out: *mut u8,
        cap: usize,
    ) -> usize;
    fn format_list(
        tag: *const u8,
        n: usize,
        kind: *const u8,
        k: usize,
        style: *const u8,
        s: usize,
        items: *const [usize; 2],
        count: usize,
        out: *mut u8,
        cap: usize,
    ) -> usize;
    fn currency_digits(code: *const u8, n: usize) -> i32;
    fn format_number(
        tag: *const u8,
        n: usize,
        value: f64,
        percent: bool,
        compact: u8,
        grouping: *const u8,
        g: usize,
        sign: *const u8,
        s: usize,
        min_integer: i16,
        min_fraction: i16,
        max_fraction: i16,
        min_significant: i16,
        max_significant: i16,
        compact_default: bool,
        code: *const u8,
        code_len: usize,
        display: *const u8,
        display_len: usize,
        accounting: bool,
        out: *mut u8,
        cap: usize,
    ) -> usize;
    fn plural_rules(
        tag: *const u8,
        n: usize,
        ordinal: bool,
        categories: bool,
        value: f64,
        minimum: i16,
        maximum: i16,
        out: *mut u8,
        cap: usize,
    ) -> usize;
    fn date(
        tag: *const u8,
        n: usize,
        ms: f64,
        offset: i32,
        fields: *const u8,
        len: usize,
        length: u8,
        precision: u8,
        year: u8,
        zone: u8,
        out: *mut u8,
        cap: usize,
        two_digit_month: u8,
        two_digit_day: u8,
        two_digit_hour: u8,
    ) -> usize;
    fn relative(
        tag: *const u8,
        n: usize,
        value: f64,
        unit: *const u8,
        u: usize,
        style: *const u8,
        s: usize,
        auto: bool,
        out: *mut u8,
        cap: usize,
    ) -> usize;
    fn display(
        tag: *const u8,
        n: usize,
        kind: u8,
        code: *const u8,
        len: usize,
        style: u8,
        out: *mut u8,
        cap: usize,
    ) -> usize;
    fn zone_offset(zone: *const u8, len: usize, ms: f64) -> i32;
    fn zone_name(
        tag: *const u8,
        n: usize,
        zone: *const u8,
        len: usize,
        ms: f64,
        style: u8,
        out: *mut u8,
        cap: usize,
    ) -> usize;
}

// The host writes a complete UTF-8 result or returns the required byte count.
// A zero count means that the requested operation is unavailable.
fn output(call: impl Fn(*mut u8, usize) -> usize) -> Option<String> {
    let mut buf = [0; 256];
    let len = call(buf.as_mut_ptr(), buf.len());
    if len == 0 {
        return None;
    }
    if len <= buf.len() {
        return std::str::from_utf8(&buf[..len]).ok().map(str::to_owned);
    }
    let mut buf = vec![0; len];
    if call(buf.as_mut_ptr(), len) != len {
        return None;
    }
    String::from_utf8(buf).ok()
}

// Intl emits only CLDR fields and literals here. Field names must be static
// in Parts, just as they are for ICU4X Writeable.
fn parts(result: String) -> Option<Parts> {
    const FIELDS: &[&str] = &[
        "literal",
        "weekday",
        "era",
        "year",
        "relatedYear",
        "yearName",
        "month",
        "day",
        "dayPeriod",
        "hour",
        "minute",
        "second",
        "fractionalSecond",
        "timeZoneName",
        "integer",
        "fraction",
        "group",
        "decimal",
        "minusSign",
        "plusSign",
        "percentSign",
        "currency",
        "nan",
        "infinity",
        "compact",
        "element",
        "unknown",
    ];
    let mut result = result.split('\0');
    let mut parts = Vec::new();
    while let Some(key) = result.next() {
        let kind = *FIELDS.iter().find(|&&s| s == key)?;
        parts.push((kind, result.next()?.to_owned()));
    }
    Some(parts)
}

impl LocaleProvider for WebIntl {
    fn resolve_locale(&self, tag: &str, operation: LocaleOperation) -> Option<LocaleRecord> {
        let operation = match operation {
            LocaleOperation::Canonicalize => 0,
            LocaleOperation::Maximize => 1,
            LocaleOperation::Minimize => 2,
        };
        let record = output(|out, cap| unsafe {
            locale_record(tag.as_ptr(), tag.len(), operation, out, cap)
        })?;
        // A Unicode locale identifier cannot contain a NUL. Empty optional
        // fields represent undefined script and region, not empty strings.
        let mut fields = record.split('\0');
        let tag = fields.next()?.to_owned();
        let base_name = fields.next()?.to_owned();
        let language = fields.next()?.to_owned();
        let script = fields.next()?;
        let region = fields.next()?;
        Some(LocaleRecord {
            tag,
            base_name,
            language,
            script: (!script.is_empty()).then(|| script.to_owned()),
            region: (!region.is_empty()).then(|| region.to_owned()),
        })
    }
}

impl ListProvider for WebIntl {
    fn format(&self, r: ListRequest<'_>) -> Option<Parts> {
        // Borrow each UTF-8 string separately. The host returns element
        // indices so the field separator can never collide with item text.
        let items: Vec<_> = r
            .items
            .iter()
            .map(|v| [v.as_ptr() as usize, v.len()])
            .collect();
        let result = output(|out, cap| unsafe {
            format_list(
                r.locale.as_ptr(),
                r.locale.len(),
                r.kind.as_ptr(),
                r.kind.len(),
                r.style.as_ptr(),
                r.style.len(),
                items.as_ptr(),
                items.len(),
                out,
                cap,
            )
        })?;
        // A successful empty list still needs a non-empty reply from output().
        if result == "-" {
            return Some(Parts::new());
        }
        let mut fields = parts(result)?;
        for (kind, value) in &mut fields {
            match *kind {
                "element" => *value = r.items.get(value.parse::<usize>().ok()?)?.clone(),
                "literal" => (),
                _ => return None,
            }
        }
        Some(fields)
    }
}

impl NumberProvider for WebIntl {
    fn format(&self, r: NumberRequest<'_>) -> Option<Parts> {
        self.number_parts(r, "", "", false)
    }

    fn currency_digits(&self, code: &str) -> Option<u8> {
        u8::try_from(unsafe { currency_digits(code.as_ptr(), code.len()) }).ok()
    }

    fn format_currency(
        &self,
        r: NumberRequest<'_>,
        code: &str,
        display: &str,
        sign: &str,
    ) -> Option<Parts> {
        self.number_parts(r, code, display, sign == "accounting")
    }
}

impl WebIntl {
    fn number_parts(
        &self,
        r: NumberRequest<'_>,
        code: &str,
        display: &str,
        accounting: bool,
    ) -> Option<Parts> {
        let compact = match (r.notation, r.compact_display) {
            ("compact", "long") => 2,
            ("compact", _) => 1,
            _ => 0,
        };
        let d = r.digits;
        parts(output(|out, cap| unsafe {
            format_number(
                r.locale.as_ptr(),
                r.locale.len(),
                r.value,
                r.style == "percent",
                compact,
                r.grouping.as_ptr(),
                r.grouping.len(),
                r.sign_display.as_ptr(),
                r.sign_display.len(),
                d.minimum_integer,
                d.minimum_fraction,
                d.maximum_fraction,
                d.minimum_significant,
                d.maximum_significant,
                r.compact_default,
                code.as_ptr(),
                code.len(),
                display.as_ptr(),
                display.len(),
                accounting,
                out,
                cap,
            )
        })?)
    }
}

impl PluralRulesProvider for WebIntl {
    fn categories(&self, locale: &str, ordinal: bool) -> Option<Vec<String>> {
        let names = output(|out, cap| unsafe {
            plural_rules(
                locale.as_ptr(),
                locale.len(),
                ordinal,
                true,
                0.0,
                0,
                0,
                out,
                cap,
            )
        })?;
        Some(names.split(',').map(str::to_owned).collect())
    }

    fn select(&self, r: PluralRequest<'_>, value: f64) -> Option<String> {
        output(|out, cap| unsafe {
            plural_rules(
                r.locale.as_ptr(),
                r.locale.len(),
                r.ordinal,
                false,
                value,
                r.minimum_fraction,
                r.maximum_fraction,
                out,
                cap,
            )
        })
    }
}

impl DateTimeProvider for WebIntl {
    fn supports_locale(&self, tag: &str) -> bool {
        unsafe { supported(tag.as_ptr(), tag.len()) != 0 }
    }
    fn format(&self, r: DateTimeRequest<'_>) -> Option<Parts> {
        let zone = match r.long_offset {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        };
        parts(output(|out, cap| unsafe {
            date(
                r.locale.as_ptr(),
                r.locale.len(),
                r.epoch_ms as f64,
                r.offset_seconds,
                r.fields.as_ptr(),
                r.fields.len(),
                r.length,
                r.precision,
                r.year_style,
                zone,
                out,
                cap,
                r.two_digit_month.into(),
                r.two_digit_day.into(),
                r.two_digit_hour.into(),
            )
        })?)
    }
}
impl RelativeTimeProvider for WebIntl {
    fn format(&self, r: RelativeTimeRequest<'_>) -> Option<Parts> {
        parts(output(|out, cap| unsafe {
            relative(
                r.locale.as_ptr(),
                r.locale.len(),
                r.value,
                r.unit.as_ptr(),
                r.unit.len(),
                r.style.as_ptr(),
                r.style.len(),
                r.auto,
                out,
                cap,
            )
        })?)
    }
}
impl CollationProvider for WebIntl {
    fn compare(&self, r: CollationRequest<'_>) -> Option<Ordering> {
        let order = unsafe {
            compare(
                r.locale.as_ptr(),
                r.locale.len(),
                r.left.as_ptr(),
                r.left.len(),
                r.right.as_ptr(),
                r.right.len(),
                r.sensitivity,
                r.ignore_punctuation,
            )
        };
        (-1..=1).contains(&order).then(|| order.cmp(&0))
    }
}
impl WordBreakProvider for WebIntl {
    fn segments(&self, locale: &str, text: &[u16], emit: &mut dyn FnMut(usize, WordKind)) {
        if text.is_empty() {
            return;
        }
        // At most one boundary per UTF-16 unit. Two low bits encode its kind.
        if text.len() <= u32::MAX as usize >> 2 {
            let mut boundaries = vec![0u32; text.len()];
            let count = unsafe {
                words(
                    locale.as_ptr(),
                    locale.len(),
                    text.as_ptr(),
                    text.len(),
                    boundaries.as_mut_ptr(),
                )
            };
            if let Some(values) = boundaries.get(..count) {
                if values
                    .last()
                    .is_some_and(|n| (n >> 2) as usize == text.len())
                    && values[0] >> 2 > 0
                    && values.windows(2).all(|w| w[0] >> 2 < w[1] >> 2)
                {
                    for &entry in values {
                        emit(
                            (entry >> 2) as usize,
                            match entry & 3 {
                                1 => WordKind::Letter,
                                2 => WordKind::Number,
                                _ => WordKind::None,
                            },
                        );
                    }
                    return;
                }
            }
        }
        UnicodeWordBreakProvider.segments(locale, text, emit)
    }
}

impl DisplayNamesProvider for WebIntl {
    fn name(
        &self,
        tag: &str,
        kind: DisplayNameKind,
        code: &str,
        style: DisplayNameStyle,
    ) -> Option<String> {
        let kind = match kind {
            DisplayNameKind::Region => 0,
            DisplayNameKind::Script => 1,
            DisplayNameKind::Language { dialect: true } => 2,
            DisplayNameKind::Language { dialect: false } => 3,
            DisplayNameKind::Currency => 4,
            DisplayNameKind::Calendar => 5,
            DisplayNameKind::DateTimeField => 6,
        };
        let style = match style {
            DisplayNameStyle::Long => 0,
            DisplayNameStyle::Short => 1,
            DisplayNameStyle::Narrow => 2,
        };
        output(|out, cap| unsafe {
            display(
                tag.as_ptr(),
                tag.len(),
                kind,
                code.as_ptr(),
                code.len(),
                style,
                out,
                cap,
            )
        })
    }
}

impl TimeZoneOffsetProvider for WebIntl {
    fn offset_seconds(&self, zone: &str, epoch_ms: i64) -> Option<i32> {
        let seconds = unsafe { zone_offset(zone.as_ptr(), zone.len(), epoch_ms as f64) };
        (seconds != i32::MIN).then_some(seconds)
    }
}

impl TimeZoneNamesProvider for WebIntl {
    fn name(&self, r: TimeZoneNameRequest<'_>) -> Option<String> {
        let style = match r.style {
            TimeZoneNameStyle::Short => 0,
            TimeZoneNameStyle::Long => 1,
            TimeZoneNameStyle::ShortGeneric => 2,
            TimeZoneNameStyle::LongGeneric => 3,
        };
        output(|out, cap| unsafe {
            zone_name(
                r.locale.as_ptr(),
                r.locale.len(),
                r.zone.as_ptr(),
                r.zone.len(),
                r.epoch_ms as f64,
                style,
                out,
                cap,
            )
        })
    }
}
