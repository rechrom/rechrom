//! Named time zone rules, independent of localized display names.
use std::sync::OnceLock;

pub trait TimeZoneOffsetProvider: Send + Sync {
    /// Seconds east of UTC at a Unix instant in milliseconds, including DST.
    /// Return None for an unknown IANA identifier or unavailable rules.
    fn offset_seconds(&self, zone: &str, epoch_ms: i64) -> Option<i32>;
}

/// Immutable bundled IANA rules for standalone contexts. Never reads OS files.
pub struct JiffTimeZoneOffsetProvider;

impl TimeZoneOffsetProvider for JiffTimeZoneOffsetProvider {
    fn offset_seconds(&self, zone: &str, epoch_ms: i64) -> Option<i32> {
        static DATABASE: OnceLock<jiff::tz::TimeZoneDatabase> = OnceLock::new();
        let database = DATABASE.get_or_init(jiff::tz::TimeZoneDatabase::bundled);
        let zone = database.get(zone).ok()?;
        // ECMA-262 covers more years than Jiff. Preserve the rule at the
        // nearest endpoint for dates outside the bundled provider's range.
        let ms = epoch_ms.clamp(
            jiff::Timestamp::MIN.as_millisecond(),
            jiff::Timestamp::MAX.as_millisecond(),
        );
        let instant = jiff::Timestamp::from_millisecond(ms).ok()?;
        Some(zone.to_offset(instant).seconds())
    }
}
