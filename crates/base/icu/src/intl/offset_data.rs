//! ICU4X's dynamic CompositeFieldSet requires *all* zone name markers at
//! compile time, even for GMT offsets. Restrict its data to the markers
//! actually used by offset formatting. The optional provider formats names.
//! Keep this list in sync with icu_datetime 2.3 provider/mod.rs.
use icu_datetime::provider::{names::*, semantic_skeletons::*, time_zones::*};
use icu_provider::prelude::*;

pub(super) struct OffsetData;

macro_rules! forward {
    ($baked:path => $($marker:ty),+ $(,)?) => {$(
        impl DataProvider<$marker> for OffsetData {
            fn load(&self, req: DataRequest) -> Result<DataResponse<$marker>, DataError> {
                $baked.load(req)
            }
        }
    )+};
}

forward!(icu_calendar::provider::Baked =>
    icu_calendar::provider::CalendarJapaneseModernV1,
    icu_calendar::provider::CalendarPreferredV1,
);
forward!(icu_decimal::provider::Baked =>
    icu_decimal::provider::DecimalDigitsV1,
    icu_decimal::provider::DecimalSymbolsV1,
);
forward!(icu_datetime::provider::Baked =>
    TimezoneNamesEssentialsV1,
    DatetimeNamesWeekdayV1, DatetimeNamesDayperiodV1,
    DatetimePatternsGlueV1, DatetimePatternsTimeV1,
    DatetimeNamesYearBuddhistV1, DatetimeNamesYearChineseV1, DatetimeNamesYearCopticV1,
    DatetimeNamesYearDangiV1, DatetimeNamesYearEthiopianV1, DatetimeNamesYearGregorianV1,
    DatetimeNamesYearHebrewV1, DatetimeNamesYearIndianV1, DatetimeNamesYearHijriV1,
    DatetimeNamesYearJapaneseV1, DatetimeNamesYearPersianV1, DatetimeNamesYearRocV1,
    DatetimeNamesMonthBuddhistV1, DatetimeNamesMonthChineseV1, DatetimeNamesMonthCopticV1,
    DatetimeNamesMonthDangiV1, DatetimeNamesMonthEthiopianV1, DatetimeNamesMonthGregorianV1,
    DatetimeNamesMonthHebrewV1, DatetimeNamesMonthIndianV1, DatetimeNamesMonthHijriV1,
    DatetimeNamesMonthJapaneseV1, DatetimeNamesMonthPersianV1, DatetimeNamesMonthRocV1,
    DatetimePatternsDateBuddhistV1, DatetimePatternsDateChineseV1, DatetimePatternsDateCopticV1,
    DatetimePatternsDateDangiV1, DatetimePatternsDateEthiopianV1, DatetimePatternsDateGregorianV1,
    DatetimePatternsDateHebrewV1, DatetimePatternsDateIndianV1, DatetimePatternsDateHijriV1,
    DatetimePatternsDateJapaneseV1, DatetimePatternsDatePersianV1, DatetimePatternsDateRocV1,
);

macro_rules! omit {
    ($($marker:ty),+ $(,)?) => {$(
        impl DataProvider<$marker> for OffsetData {
            fn load(&self, req: DataRequest) -> Result<DataResponse<$marker>, DataError> {
                Err(DataErrorKind::MarkerNotFound.with_req(<$marker>::INFO, req))
            }
        }
    )+};
}

omit!(
    TimezoneNamesCitiesOverrideV1,
    TimezoneNamesCitiesRootV1,
    TimezoneNamesLocationsOverrideV1,
    TimezoneNamesLocationsRootV1,
    TimezoneNamesGenericLongV1,
    TimezoneNamesGenericShortV1,
    TimezoneNamesSpecificLongV1,
    TimezoneNamesSpecificShortV1,
    TimezoneNamesStandardLongV1,
    icu_time::provider::TimezonePeriodsV1,
);
