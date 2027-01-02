//! Locale-sensitive ICU string casing for clients that need a UTF-16 result.
//! Like u_strToUpper and u_strToLower, retain isolated surrogate code units.
use icu_casemap::CaseMapper;
use icu_locale_core::LanguageIdentifier;

pub struct CaseMap(LanguageIdentifier);

impl CaseMap {
    pub fn new(locale: &str) -> Self {
        let name = locale
            .split(['@', '.'])
            .next()
            .unwrap_or("")
            .replace('_', "-");
        Self(name.parse().unwrap_or(LanguageIdentifier::UNKNOWN))
    }

    pub fn to_upper(&self, source: &[u16]) -> Vec<u16> {
        let mapper = CaseMapper::new();
        crate::ustring::map_utf16(source, |run, output| {
            output.push_str(&mapper.uppercase_to_string(run, &self.0))
        })
    }

    pub fn to_lower(&self, source: &[u16]) -> Vec<u16> {
        let mapper = CaseMapper::new();
        crate::ustring::map_utf16(source, |run, output| {
            output.push_str(&mapper.lowercase_to_string(run, &self.0))
        })
    }
}
