//! Only the full implementations link ICU4X's CLDR display name tables.
use super::*;
use icu_locale_core::Locale;

pub struct IcuDisplayNamesProvider;

impl DisplayNamesProvider for IcuDisplayNamesProvider {
    fn name(
        &self,
        locale: &str,
        kind: DisplayNameKind,
        code: &str,
        style: DisplayNameStyle,
    ) -> Option<String> {
        use icu_experimental::displaynames::{
            multi::{LocaleDisplayNamesFormatter, RegionDisplayNames, ScriptDisplayNames},
            DisplayNamesOptions, Fallback, LanguageDisplay, Style,
        };
        let locale = locale.parse::<Locale>().ok()?;
        let mut options = DisplayNamesOptions::default();
        options.style = Some(match style {
            DisplayNameStyle::Short => Style::Short,
            DisplayNameStyle::Narrow => Style::Narrow,
            DisplayNameStyle::Long => Style::Long,
        });
        options.fallback = Fallback::None;
        match kind {
            DisplayNameKind::Region => RegionDisplayNames::try_new(locale.into(), options)
                .ok()?
                .of(code.parse().ok()?)
                .map(str::to_owned),
            DisplayNameKind::Script => ScriptDisplayNames::try_new(locale.into(), options)
                .ok()?
                .of(code.parse().ok()?)
                .map(str::to_owned),
            DisplayNameKind::Language { dialect } => {
                options.language_display = if dialect {
                    LanguageDisplay::Dialect
                } else {
                    LanguageDisplay::Standard
                };
                let requested = code.parse::<Locale>().ok()?;
                let name = LocaleDisplayNamesFormatter::try_new(locale.into(), options)
                    .ok()?
                    .of(&requested)
                    .into_owned();
                (name != requested.to_string()).then_some(name)
            }
            _ => None,
        }
    }
}

pub struct IcuTimeZoneNamesProvider;

impl TimeZoneNamesProvider for IcuTimeZoneNamesProvider {
    fn name(&self, request: TimeZoneNameRequest<'_>) -> Option<String> {
        use icu_datetime::{
            fieldsets::builder::{FieldSetBuilder, ZoneStyle},
            input::{TimeZone, UtcOffset},
            DateTimeFormatter,
        };
        use icu_time::zone::{IanaParser, ZoneNameTimestamp};
        let locale = request.locale.parse::<Locale>().ok()?;
        let mut fields = FieldSetBuilder::new();
        fields.zone_style = Some(match request.style {
            TimeZoneNameStyle::Short => ZoneStyle::SpecificShort,
            TimeZoneNameStyle::Long => ZoneStyle::SpecificLong,
            TimeZoneNameStyle::ShortGeneric => ZoneStyle::GenericShort,
            TimeZoneNameStyle::LongGeneric => ZoneStyle::GenericLong,
        });
        let zone = if request.zone == "UTC" {
            TimeZone::from_iana_id("Etc/UTC")
        } else {
            IanaParser::new().parse(request.zone)
        };
        let input = zone
            .with_offset(Some(
                UtcOffset::try_from_seconds(request.offset_seconds).ok()?,
            ))
            .with_zone_name_timestamp(ZoneNameTimestamp::from_epoch_seconds(
                request.epoch_ms.div_euclid(1000),
            ));
        let formatter =
            DateTimeFormatter::try_new(locale.into(), fields.build_zone().ok()?).ok()?;
        Some(formatter.format(&input).to_string())
    }
}
