//! Intl.Locale parsing, canonicalization and likely subtags belong to the
//! same provider. An unsupported but valid tag can still fall back in lookup.
use icu_locale::LocaleExpander;
use icu_locale_core::Locale;

#[derive(Debug, Clone, Copy)]
pub enum LocaleOperation {
    Canonicalize,
    Maximize,
    Minimize,
}

pub struct LocaleRecord {
    pub tag: String,
    pub base_name: String,
    pub language: String,
    pub script: Option<String>,
    pub region: Option<String>,
}

pub trait LocaleProvider: Send + Sync {
    fn resolve_locale(&self, tag: &str, operation: LocaleOperation) -> Option<LocaleRecord>;
}

pub struct IcuLocaleProvider;
impl LocaleProvider for IcuLocaleProvider {
    fn resolve_locale(&self, tag: &str, operation: LocaleOperation) -> Option<LocaleRecord> {
        let mut locale = tag.parse::<Locale>().ok()?;
        match operation {
            LocaleOperation::Canonicalize => {}
            LocaleOperation::Maximize => {
                LocaleExpander::new_extended().maximize(&mut locale.id);
            }
            LocaleOperation::Minimize => {
                LocaleExpander::new_extended().minimize(&mut locale.id);
            }
        }
        Some(LocaleRecord {
            tag: locale.to_string(),
            base_name: locale.id.to_string(),
            language: locale.id.language.to_string(),
            script: locale.id.script.map(|x| x.to_string()),
            region: locale.id.region.map(|x| x.to_string()),
        })
    }
}
