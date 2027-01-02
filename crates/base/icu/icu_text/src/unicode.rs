#![allow(non_snake_case, non_upper_case_globals)]

pub use foundation::unicode::*;

pub struct UnicodeProvider;

impl IUnicodeProvider for UnicodeProvider {
    fn FoldCase(&self, source: &[u16]) -> Vec<u16> {
        crate::ubidi_ffi::fold_utf16(source)
    }

    fn Lower(&self, source: &[u16]) -> Vec<u16> {
        crate::case_map::CaseMap::new("").to_lower(source)
    }

    fn EqualIgnoringCase(&self, left: &[u16], right: &[u16]) -> bool {
        left.len() == right.len() && StartsWithIgnoringCase(left, right)
    }
}

// cpp: foundation/blink_base/wtf/text/unicode.h:145-147
pub fn HasLineBreakingPropertyComplexContext(c: i32) -> bool {
    const UCHAR_LINE_BREAK: i32 = 0x1008;
    const U_LB_COMPLEX_CONTEXT: i32 = 24;
    unsafe {
        crate::ubidi_ffi::u_getIntPropertyValue(c, UCHAR_LINE_BREAK) == U_LB_COMPLEX_CONTEXT
    }
}

// WTF unicode.h categoryMask; ICU's canonical general-category provider.
pub fn Category(code_point: i32) -> CharCategory {
    1 << unsafe { crate::ubidi_ffi::u_charType(code_point) }
}

// WTF unicode.h:141-143; ICU u_ispunct category mask.
pub fn IsPunct(c: i32) -> bool {
    matches!(unsafe { crate::ubidi_ffi::u_charType(c) }, 19..=23 | 28..=29)
}

// WTF unicode.h:137-139; string_impl.cc:987-1002.
pub fn IsPrintableChar(c: i32) -> bool {
    unsafe { crate::ubidi_ffi::u_isprint(c) != 0 }
}
/// StringImpl's UTF-16 case-insensitive comparison on a prefix. The basic
/// editing path needs Unicode case folding even without locale collation.
pub fn StartsWithIgnoringCase(text: &[u16], prefix: &[u16]) -> bool {
    if text.len() < prefix.len() {
        return false;
    }
    let Ok(len) = i32::try_from(prefix.len()) else { return false };
    // SAFETY: both borrowed spans contain at least len UTF-16 units.
    unsafe { crate::ubidi_ffi::u_memcasecmp(text.as_ptr(), prefix.as_ptr(), len, 0) == 0 }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WordBoundaryClass {
    Word,
    Space,
    Other,
}

fn WordClass(character: char) -> WordBoundaryClass {
    // ICU UCharCategory values. Letters, combining marks and numbers form a
    // word; connector punctuation keeps identifiers such as `foo_bar`
    // together. Space separators form their own selection unit.
    let category = unsafe { crate::ubidi_ffi::u_charType(character as i32) };
    if (1..=11).contains(&category) || category == 22 {
        WordBoundaryClass::Word
    } else if (12..=14).contains(&category) || character.is_whitespace() {
        WordBoundaryClass::Space
    } else {
        WordBoundaryClass::Other
    }
}

/// Returns the UTF-8 byte range selected by word-granularity editing at
/// `offset`. This is a text service; input routing and selection ownership stay
/// in their respective modules.
pub fn WordBoundaryRange(text: &str, offset: usize) -> std::ops::Range<usize> {
    if text.is_empty() {
        return 0..0;
    }
    let mut offset = offset.min(text.len());
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let probe = if offset == text.len() {
        text.char_indices()
            .next_back()
            .map_or(0, |(index, _)| index)
    } else {
        offset
    };
    let class = WordClass(
        text[probe..]
            .chars()
            .next()
            .expect("probe is a character boundary"),
    );
    let mut start = probe;
    for (index, character) in text[..probe].char_indices().rev() {
        if WordClass(character) != class {
            break;
        }
        start = index;
    }
    let mut end = probe;
    for character in text[probe..].chars() {
        if WordClass(character) != class {
            break;
        }
        end += character.len_utf8();
    }
    start..end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_boundary_range_groups_unicode_word_characters() {
        assert_eq!(WordBoundaryRange("alpha beta", 7), 6..10);
        assert_eq!(WordBoundaryRange("alpha beta", 10), 6..10);
        assert_eq!(WordBoundaryRange("cafe\u{301} noir", 5), 0..6);
    }
}

// WTF unicode.h IsSymbol/IsAlphanumeric; ICU u_issymbol/u_isalnum category masks.
pub fn IsSymbol(c: i32) -> bool {
    matches!(unsafe { crate::ubidi_ffi::u_charType(c) }, 24..=27)
}
pub fn IsAlphanumeric(c: i32) -> bool {
    matches!(unsafe { crate::ubidi_ffi::u_charType(c) }, 1..=5 | 9)
}

/// ICU UCharDirection values, preserving WTF::unicode::Direction.
pub fn Direction(character: u16) -> i32 {
    unsafe { crate::ubidi_ffi::u_charDirection(character as i32) }
}

/// ICU UCHAR_VARIATION_SELECTOR=36, uchar.h. Preserve the original source
/// property query; emoji classification separately borrows generated tables.
pub fn IsVariationSelector(code_point: u32) -> bool {
    unsafe { crate::ubidi_ffi::u_hasBinaryProperty(code_point as i32, 36) != 0 }
}
pub fn CombiningClass(code_point: u32) -> u8 {
    unsafe { crate::ubidi_ffi::u_getCombiningClass(code_point as i32) }
}

// Blink smart_replace_cf.cc:45-48,82-83 / smart_replace_icu.cc:58-65,99-105.
// Keep the native platform's predefined character classes; these are never
// derived from locale-sensitive JS/DOM text or a copied Unicode range table.
#[cfg(target_os = "macos")]
mod smart_replace_cf {
    use std::ffi::c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFCharacterSetGetPredefined(kind: i32) -> *const c_void;
        fn CFCharacterSetIsLongCharacterMember(set: *const c_void, character: u32) -> u8;
    }
    pub(super) fn Contains(kind: i32, character: u32) -> bool {
        unsafe {
            CFCharacterSetIsLongCharacterMember(CFCharacterSetGetPredefined(kind), character) != 0
        }
    }
}
pub fn SmartReplaceIsWhitespaceOrNewline(character: u32) -> bool {
    #[cfg(target_os = "macos")]
    {
        smart_replace_cf::Contains(3, character)
    }
    #[cfg(not(target_os = "macos"))]
    {
        unsafe { crate::ubidi_ffi::u_hasBinaryProperty(character as i32, 31) != 0 }
    }
}
pub fn SmartReplaceIsPunctuation(character: u32) -> bool {
    #[cfg(target_os = "macos")]
    {
        smart_replace_cf::Contains(11, character)
    }
    #[cfg(not(target_os = "macos"))]
    {
        IsPunct(character as i32)
    }
}

#[cfg(test)]
mod string_tests {
    use super::*;
    use foundation::String as BlinkString;

    #[test]
    fn non_ascii_space_matches_bidi_ws() {
        for unit in 128..=u16::MAX {
            assert_eq!(IsSpaceOrNewline(unit), Direction(unit) == 9, "{unit:04x}");
        }
    }

    #[test]
    fn full_case_folding_expands_and_is_locale_independent() {
        let text = BlinkString::FromUtf8("Straße Σςσ İI 𐐀 ﬃ".as_bytes());
        assert_eq!(text.FoldCase(&UnicodeProvider).Utf8(), "strasse σσσ i\u{307}i 𐐨 ffi");
    }

    #[test]
    fn case_folding_preserves_null_empty_and_non_scalar_code_units() {
        assert!(BlinkString::default().FoldCase(&UnicodeProvider).IsNull());
        assert_eq!(BlinkString::from("").FoldCase(&UnicodeProvider), BlinkString::from(""));
        let units = [0xd800, b'A' as u16, 0, 0xdc00, b'Z' as u16];
        let folded = BlinkString::from_utf16(&units).FoldCase(&UnicodeProvider);
        assert_eq!(folded.Span16(), Some(&[0xd800, 0x61, 0, 0xdc00, 0x7a][..]));
    }
}
