use icu_locale_core::Locale;
use std::{cell::RefCell, cmp::Ordering, collections::HashMap};

#[derive(Debug, Clone, Copy)]
pub struct CollationRequest<'a> {
    /// Includes Unicode kn and kf preferences.
    pub locale: &'a str,
    pub left: &'a str,
    pub right: &'a str,
    /// Base, accent, variant, case (0..=3).
    pub sensitivity: u8,
    pub ignore_punctuation: bool,
}
pub trait CollationProvider: Send + Sync + std::fmt::Debug {
    fn compare(&self, request: CollationRequest<'_>) -> Option<Ordering>;

    /// Blink TypeAhead uses primary strength at the start of a UTF-16 label.
    fn starts_with(&self, locale: &str, text: &[u16], prefix: &[u16]) -> bool {
        use icu_segmenter::GraphemeClusterSegmenter;
        if prefix.is_empty() {
            return true;
        }
        // The same candidate ranges as CollationSearch::next at offset zero.
        let segmenter = GraphemeClusterSegmenter::new();
        let max = segmenter.segment_utf16(prefix).count().saturating_mul(2) + 4;
        let right = String::from_utf16_lossy(prefix);
        for end in segmenter.segment_utf16(text).skip(1).take(max) {
            let left = String::from_utf16_lossy(&text[..end]);
            match self.compare(CollationRequest {
                locale,
                left: &left,
                right: &right,
                sensitivity: 0,
                ignore_punctuation: false,
            }) {
                Some(Ordering::Equal) => return true,
                Some(Ordering::Less) => {}
                _ => break,
            }
        }
        false
    }
}

#[derive(Debug)]
pub struct IcuCollationProvider;
// V8's Intl::CompareStrings with the icu::Collator JSCollator::New built:
// strength from sensitivity, UCOL_ALTERNATE_HANDLING shifted for
// ignorePunctuation, kn/kf through the locale's Unicode extensions.
impl CollationProvider for IcuCollationProvider {
    fn compare(&self, request: CollationRequest<'_>) -> Option<Ordering> {
        use icu_collator::{
            options::{AlternateHandling, CaseLevel, CollatorOptions, Strength},
            CollatorBorrowed,
        };
        thread_local! {
            static COLLATORS: RefCell<HashMap<(String, u8, bool), CollatorBorrowed<'static>>> =
                RefCell::new(HashMap::new());
        }
        let CollationRequest {
            locale,
            left,
            right,
            sensitivity,
            ignore_punctuation,
        } = request;
        let key = (locale.to_string(), sensitivity, ignore_punctuation);
        COLLATORS.with(|collators| {
            let mut collators = collators.borrow_mut();
            if !collators.contains_key(&key) {
                let mut options = CollatorOptions::default();
                options.strength = Some(match sensitivity {
                    0 | 3 => Strength::Primary,
                    1 => Strength::Secondary,
                    _ => Strength::Tertiary,
                });
                if sensitivity == 3 {
                    options.case_level = Some(CaseLevel::On);
                }
                if ignore_punctuation {
                    options.alternate_handling = Some(AlternateHandling::Shifted);
                }
                let collator =
                    CollatorBorrowed::try_new(locale.parse::<Locale>().ok()?.into(), options)
                        .ok()?;
                collators.insert(key.clone(), collator);
            }
            collators
                .get(&key)
                .map(|collator| collator.compare(left, right))
        })
    }
    fn starts_with(&self, locale: &str, text: &[u16], prefix: &[u16]) -> bool {
        crate::string_search::find_in_locale(locale, prefix, text)
            .is_some_and(|(start, _)| start == 0)
    }
}
