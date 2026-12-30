//! Likely-subtag data for Intl.Locale. The caller retains locale extensions.
use icu_locale::{LanguageIdentifier, LocaleExpander};

#[derive(Debug, Clone, Copy)]
pub enum LocaleOperation {
    Maximize,
    Minimize,
}

pub trait LocaleProvider: Send + Sync {
    fn transform(&self, base_name: &str, operation: LocaleOperation) -> Option<String>;
}

pub struct IcuLocaleProvider;
impl LocaleProvider for IcuLocaleProvider {
    fn transform(&self, base_name: &str, operation: LocaleOperation) -> Option<String> {
        let mut id = base_name.parse::<LanguageIdentifier>().ok()?;
        let expander = LocaleExpander::new_extended();
        match operation {
            LocaleOperation::Maximize => expander.maximize(&mut id),
            LocaleOperation::Minimize => expander.minimize(&mut id),
        };
        Some(id.to_string())
    }
}
