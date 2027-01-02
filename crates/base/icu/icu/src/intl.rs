//! Context-owned internationalization services. Locale and time zone preferences
//! stay on the platform. Providers must answer synchronously on any thread.
use std::sync::Arc;

mod collation;
mod date;
mod list;
mod locale;
mod number;
pub use list::{IcuListProvider, ListProvider, ListRequest};
pub use locale::{IcuLocaleProvider, LocaleOperation, LocaleProvider, LocaleRecord};
pub use number::{
    DigitOptions, IcuNumberProvider, IcuPluralRulesProvider, NumberProvider, NumberRequest,
    PluralRequest, PluralRulesProvider,
};
mod offset_data;
mod time_zone_offset;
pub use time_zone_offset::{JiffTimeZoneOffsetProvider, TimeZoneOffsetProvider};
pub mod parts;
mod relative;
pub use collation::{CollationProvider, CollationRequest, IcuCollationProvider};
pub use date::{DateTimeProvider, DateTimeRequest, IcuDateTimeProvider};
pub use relative::{IcuRelativeTimeProvider, RelativeTimeProvider, RelativeTimeRequest};
mod names;
pub use names::{IcuDisplayNamesProvider, IcuTimeZoneNamesProvider};
pub use icu_break::words::{
    IcuWordBreakProvider, TextBreakLocale, UnicodeWordBreakProvider, WordBreakProvider, WordKind,
};

#[derive(Clone)]
pub struct IntlProvider {
    pub word_break: Arc<dyn WordBreakProvider>,
    pub collation: Arc<dyn CollationProvider>,
    pub locale: Arc<dyn LocaleProvider>,
    pub list: Arc<dyn ListProvider>,
    pub number: Arc<dyn NumberProvider>,
    pub plural_rules: Arc<dyn PluralRulesProvider>,
    pub date_time: Arc<dyn DateTimeProvider>,
    pub relative_time: Arc<dyn RelativeTimeProvider>,
    pub display_names: Arc<dyn DisplayNamesProvider>,
    pub time_zone_offset: Arc<dyn TimeZoneOffsetProvider>,
    pub time_zone_names: Arc<dyn TimeZoneNamesProvider>,
}

impl IntlProvider {
    /// Keep Unicode boundaries, locale formatting and IANA offset rules.
    pub fn minimal() -> Self {
        Self {
            word_break: Arc::new(UnicodeWordBreakProvider),
            collation: Arc::new(IcuCollationProvider),
            locale: Arc::new(IcuLocaleProvider),
            list: Arc::new(IcuListProvider),
            number: Arc::new(IcuNumberProvider),
            plural_rules: Arc::new(IcuPluralRulesProvider),
            date_time: Arc::new(IcuDateTimeProvider),
            relative_time: Arc::new(IcuRelativeTimeProvider),
            display_names: Arc::new(NoNames),
            time_zone_offset: Arc::new(JiffTimeZoneOffsetProvider),
            time_zone_names: Arc::new(NoNames),
        }
    }

    pub fn full() -> Self {
        Self {
            word_break: Arc::new(IcuWordBreakProvider),
            collation: Arc::new(IcuCollationProvider),
            locale: Arc::new(IcuLocaleProvider),
            list: Arc::new(IcuListProvider),
            number: Arc::new(IcuNumberProvider),
            plural_rules: Arc::new(IcuPluralRulesProvider),
            date_time: Arc::new(IcuDateTimeProvider),
            relative_time: Arc::new(IcuRelativeTimeProvider),
            display_names: Arc::new(IcuDisplayNamesProvider),
            time_zone_offset: Arc::new(JiffTimeZoneOffsetProvider),
            time_zone_names: Arc::new(IcuTimeZoneNamesProvider),
        }
    }
}

impl Default for IntlProvider {
    fn default() -> Self {
        if cfg!(target_arch = "wasm32") {
            Self::minimal()
        } else {
            Self::full()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayNameKind {
    Region,
    Script,
    Language { dialect: bool },
    Currency,
    Calendar,
    DateTimeField,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayNameStyle {
    Long,
    Short,
    Narrow,
}

pub trait DisplayNamesProvider: Send + Sync {
    /// None delegates to the ECMA-402 fallback option (code or undefined).
    fn name(
        &self,
        locale: &str,
        kind: DisplayNameKind,
        code: &str,
        style: DisplayNameStyle,
    ) -> Option<String>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeZoneNameStyle {
    Short,
    Long,
    ShortGeneric,
    LongGeneric,
}

#[derive(Clone, Copy, Debug)]
pub struct TimeZoneNameRequest<'a> {
    pub locale: &'a str,
    pub zone: &'a str,
    pub epoch_ms: i64,
    pub offset_seconds: i32,
    pub style: TimeZoneNameStyle,
}

pub trait TimeZoneNamesProvider: Send + Sync {
    /// None uses the localized GMT offset calculated for this instant.
    fn name(&self, request: TimeZoneNameRequest<'_>) -> Option<String>;
}

struct NoNames;
impl DisplayNamesProvider for NoNames {
    fn name(&self, _: &str, _: DisplayNameKind, _: &str, _: DisplayNameStyle) -> Option<String> {
        None
    }
}
impl TimeZoneNamesProvider for NoNames {
    fn name(&self, _: TimeZoneNameRequest<'_>) -> Option<String> {
        None
    }
}
