use super::parts::{flatten, innermost, Parts};
use icu_list::{
    options::{ListFormatterOptions, ListLength},
    ListFormatter,
};
use icu_locale_core::Locale;

#[derive(Debug, Clone, Copy)]
pub struct ListRequest<'a> {
    pub locale: &'a str,
    /// ECMA-402 conjunction, disjunction or unit, with a validated length.
    pub kind: &'a str,
    pub style: &'a str,
    pub items: &'a [String],
}

pub trait ListProvider: Send + Sync {
    fn format(&self, request: ListRequest<'_>) -> Option<Parts>;
}

pub struct IcuListProvider;
impl ListProvider for IcuListProvider {
    fn format(&self, r: ListRequest<'_>) -> Option<Parts> {
        let locale = r.locale.parse::<Locale>().ok()?;
        let options = ListFormatterOptions::default().with_length(match r.style {
            "short" => ListLength::Short,
            "narrow" => ListLength::Narrow,
            _ => ListLength::Wide,
        });
        let formatter = match r.kind {
            "disjunction" => ListFormatter::try_new_or(locale.into(), options),
            "unit" => ListFormatter::try_new_unit(locale.into(), options),
            _ => ListFormatter::try_new_and(locale.into(), options),
        }
        .ok()?;
        flatten(
            &formatter.format(r.items.iter().map(String::as_str)),
            innermost,
        )
        .ok()
    }
}
