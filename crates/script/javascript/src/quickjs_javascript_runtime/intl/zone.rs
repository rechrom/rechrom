//! ECMA-402 time zone identifiers and UTC offsets.
//!
//! V8 delegates both to ICU (src/objects/js-date-time-format.cc:
//! JSDateTimeFormat::CanonicalizeTimeZoneID, Intl::IsValidTimeZoneName,
//! TimeZoneIdToString; ICU icu::TimeZone::getCanonicalID / getOffset). Here
//! ICU4X (icu_time) supplies the CLDR identity, canonical id and display-name
//! identity, and jiff's bundled IANA database supplies the transition rules
//! ICU keeps in zoneinfo64. Neither reads the host: the embedding's default
//! zone arrives as a typed `HostTimeZone` value.
use super::super::HostTimeZone;
use icu_time::zone::iana::IanaParserExtended;
use icu_time::zone::{IanaParser, TimeZone, WindowsParser};
use std::sync::OnceLock;

/// ICU's canonical ids are CLDR's "first alias" ids (bcp47/timezone.xml),
/// which keep the pre-rename spelling of a few IANA zones;
/// icu::TimeZone::getCanonicalID and so V8's resolvedOptions().timeZone and
/// Intl.supportedValuesOf('timeZone') return these. ICU4X reports the current
/// IANA spelling, so map it back.
const CLDR_LEGACY_CANONICAL: &[(&str, &str)] = &[
    ("Africa/Asmara", "Africa/Asmera"),
    ("America/Argentina/Buenos_Aires", "America/Buenos_Aires"),
    ("America/Argentina/Catamarca", "America/Catamarca"),
    ("America/Argentina/Cordoba", "America/Cordoba"),
    ("America/Argentina/Jujuy", "America/Jujuy"),
    ("America/Argentina/Mendoza", "America/Mendoza"),
    ("America/Atikokan", "America/Coral_Harbour"),
    ("America/Indiana/Indianapolis", "America/Indianapolis"),
    ("America/Kentucky/Louisville", "America/Louisville"),
    ("America/Nuuk", "America/Godthab"),
    ("Asia/Ho_Chi_Minh", "Asia/Saigon"),
    ("Asia/Kathmandu", "Asia/Katmandu"),
    ("Asia/Kolkata", "Asia/Calcutta"),
    ("Asia/Yangon", "Asia/Rangoon"),
    ("Atlantic/Faroe", "Atlantic/Faeroe"),
    ("Europe/Kyiv", "Europe/Kiev"),
    ("Pacific/Chuuk", "Pacific/Truk"),
    ("Pacific/Kanton", "Pacific/Enderbury"),
    ("Pacific/Pohnpei", "Pacific/Ponape"),
];

fn legacy(canonical: &str) -> &str {
    CLDR_LEGACY_CANONICAL
        .iter()
        .find(|(iana, _)| *iana == canonical)
        .map_or(canonical, |(_, cldr)| cldr)
}

fn is_utc(zone: TimeZone) -> bool {
    matches!(zone.0.as_str(), "utc" | "gmt")
}

/// ECMA-402 offset time zone identifiers (`+05:30`, `-0800`, `+01`),
/// normalised to `±HH:MM`.
fn parse_offset(name: &str) -> Option<i32> {
    let bytes = name.as_bytes();
    let sign = match bytes.first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let digits = |s: &[u8]| -> Option<i32> {
        (s.len() == 2 && s.iter().all(u8::is_ascii_digit))
            .then(|| ((s[0] - b'0') * 10 + (s[1] - b'0')) as i32)
    };
    let rest = &bytes[1..];
    let (hours, minutes) = match rest.len() {
        2 => (digits(rest)?, 0),
        4 => (digits(&rest[..2])?, digits(&rest[2..])?),
        5 if rest[2] == b':' => (digits(&rest[..2])?, digits(&rest[3..])?),
        _ => return None,
    };
    (hours <= 23 && minutes <= 59).then_some(sign * (hours * 3600 + minutes * 60))
}

fn format_offset(seconds: i32) -> String {
    let sign = if seconds < 0 { '-' } else { '+' };
    let minutes = seconds.abs() / 60;
    format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

/// JSDateTimeFormat::CanonicalizeTimeZoneID + TimeZoneIdToString: the id
/// resolvedOptions().timeZone reports, or None for an invalid id
/// (RangeError "Invalid time zone specified").
pub(super) fn Canonicalize(name: &str) -> Option<String> {
    if let Some(offset) = parse_offset(name) {
        return Some(format_offset(offset));
    }
    let upper = name.to_ascii_uppercase();
    if matches!(upper.as_str(), "UTC" | "GMT" | "ETC/UTC" | "ETC/GMT") {
        return Some("UTC".into());
    }
    let parsed = IanaParserExtended::new().parse(name);
    if parsed.time_zone.is_unknown() {
        return None;
    }
    if is_utc(parsed.time_zone) {
        return Some("UTC".into());
    }
    Some(legacy(parsed.canonical).to_owned())
}

/// The host zone the embedding sampled (ICU's TimeZone::detectHostTimeZone
/// in V8's Intl::DefaultTimeZone), canonicalised; UTC when the host has
/// none or names a zone CLDR does not know.
pub(super) fn ResolveHostDefault(host: Option<&HostTimeZone>) -> String {
    match host {
        Some(HostTimeZone::Iana(name)) => Canonicalize(name),
        Some(HostTimeZone::Windows { key_name, region }) => {
            let parser = WindowsParser::new();
            let region = region
                .as_deref()
                .and_then(|r| r.parse::<icu_locale::subtags::Region>().ok());
            parser
                .parse(key_name, region)
                .or_else(|| parser.parse(key_name, None))
                .and_then(|zone| {
                    if is_utc(zone) {
                        return Some("UTC".to_owned());
                    }
                    IanaParserExtended::new()
                        .iter()
                        .find(|entry| entry.time_zone == zone)
                        .map(|entry| legacy(entry.canonical).to_owned())
                })
        }
        None => None,
    }
    .unwrap_or_else(|| "UTC".into())
}

/// Intl.supportedValuesOf('timeZone'): ICU's canonical location zones
/// (UCAL_ZONE_TYPE_CANONICAL_LOCATION) plus "UTC", sorted.
pub(super) fn Supported() -> Vec<String> {
    let mut zones: Vec<String> = IanaParserExtended::new()
        .iter()
        .filter(|entry| !entry.time_zone.is_unknown() && !entry.canonical.starts_with("Etc/"))
        .map(|entry| legacy(entry.canonical).to_owned())
        .collect();
    zones.push("UTC".into());
    zones.sort_unstable();
    zones.dedup();
    zones
}

fn database() -> &'static jiff::tz::TimeZoneDatabase {
    // Immutable bundled IANA data (jiff-tzdb), never the host zoneinfo.
    static DATABASE: OnceLock<jiff::tz::TimeZoneDatabase> = OnceLock::new();
    DATABASE.get_or_init(jiff::tz::TimeZoneDatabase::bundled)
}

/// ICU TimeZone::getOffset(date, local=false): the UTC offset in seconds of
/// a canonical id (as returned by `Canonicalize`) at `epoch_ms`.
pub(super) fn OffsetSeconds(canonical: &str, epoch_ms: f64) -> i32 {
    if canonical == "UTC" {
        return 0;
    }
    if let Some(offset) = parse_offset(canonical) {
        return offset;
    }
    let zone = database().get(canonical).or_else(|_| {
        // A CLDR legacy spelling the bundled database lacks as a link.
        let current = CLDR_LEGACY_CANONICAL
            .iter()
            .find(|(_, cldr)| *cldr == canonical)
            .map_or(canonical, |(iana, _)| iana);
        database().get(current)
    });
    let Ok(zone) = zone else {
        return 0;
    };
    // ECMA-262 time values reach +-8.64e15 ms; jiff's range is years
    // -9999..=9999. Outside it the zone's rule at the range end applies.
    let min = jiff::Timestamp::MIN.as_millisecond() as f64;
    let max = jiff::Timestamp::MAX.as_millisecond() as f64;
    let clamped = epoch_ms.clamp(min, max) as i64;
    jiff::Timestamp::from_millisecond(clamped)
        .map(|timestamp| zone.to_offset(timestamp).seconds())
        .unwrap_or(0)
}

/// The CLDR identity ICU4X names a zone by in time zone display names.
pub(super) fn DisplayIdentity(canonical: &str) -> TimeZone {
    if canonical == "UTC" {
        return TimeZone::from_iana_id("Etc/UTC");
    }
    if parse_offset(canonical).is_some() {
        return TimeZone::UNKNOWN;
    }
    IanaParser::new().parse(canonical)
}
