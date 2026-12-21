//! third_party/liburlpattern/utils.h and utils.cc.

use icu_properties::props::{IdContinue, IdStart};
use icu_properties::CodePointSetData;

/// The "full wildcard" regex pattern (utils.h:22). This regex value is
/// treated specially resulting in a kFullWildcard part instead of a kRegex
/// part.
#[allow(non_upper_case_globals)]
pub const kFullWildcardRegex: &str = ".*";

/// utils.h:34-35 EncodeCallback: validates a plain-text part of the pattern
/// and returns its encoded value, or the error message (absl::Status).
pub type EncodeCallback<'a> = &'a dyn Fn(&str) -> Result<String, String>;

// utils.cc:14-15.
const REGEXP_SPECIAL_CHARACTERS: &str = ".+*?^${}()[]|/\\";
const PATTERN_SPECIAL_CHARACTERS: &str = "+*?:{}()\\";

// utils.cc:17-25 EscapeStringAndAppendInternal. Every special character is
// ASCII, so a code point never matches inside a multi-byte sequence.
fn EscapeStringAndAppendInternal(input: &str, append_target: &mut String, special_chars: &str) {
    for c in input.chars() {
        if c.is_ascii() && special_chars.contains(c) {
            append_target.push('\\');
        }
        append_target.push(c);
    }
}

/// utils.cc:29-36 EscapedRegexpStringLength.
pub fn EscapedRegexpStringLength(input: &str) -> usize {
    input.len() + input.bytes().filter(|&b| REGEXP_SPECIAL_CHARACTERS.as_bytes().contains(&b)).count()
}

/// utils.cc:38-42 EscapeRegexpStringAndAppend.
pub fn EscapeRegexpStringAndAppend(input: &str, append_target: &mut String) {
    EscapeStringAndAppendInternal(input, append_target, REGEXP_SPECIAL_CHARACTERS)
}

/// utils.cc:44-48 EscapePatternStringAndAppend.
pub fn EscapePatternStringAndAppend(input: &str, append_target: &mut String) {
    EscapeStringAndAppendInternal(input, append_target, PATTERN_SPECIAL_CHARACTERS)
}

/// utils.cc:50-55 EscapeRegexpString.
pub fn EscapeRegexpString(input: &str) -> String {
    let mut result = String::with_capacity(EscapedRegexpStringLength(input));
    EscapeRegexpStringAndAppend(input, &mut result);
    result
}

/// utils.cc:57-73 IsNameCodepoint: group names follow the JavaScript
/// identifier restrictions (v8 char-predicates.cc), without the backslash
/// escapes.
pub fn IsNameCodepoint(c: char, first_codepoint: bool) -> bool {
    if first_codepoint {
        return CodePointSetData::new::<IdStart>().contains(c) || c == '$' || c == '_';
    }
    CodePointSetData::new::<IdContinue>().contains(c)
        || c == '$'
        || c == '_'
        || c == '\u{200c}'
        || c == '\u{200d}'
}
