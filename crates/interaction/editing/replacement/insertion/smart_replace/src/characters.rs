// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Source commands/smart_replace_cf.cc:36-94 and smart_replace_icu.cc:54-115.
use foundation::unicode;

pub(super) fn IsCharacterSmartReplaceExempt(c: u32, previous: bool, mac: bool) -> bool {
    if unicode::SmartReplaceIsWhitespaceOrNewline(c) {
        return true;
    }
    // CoreFoundation uses an exclusive length. ICU adds an inclusive range.
    let extra = u32::from(!mac);
    if [
        (0x1100, 256),
        (0x2E80, 352),
        (0x2FF0, 464),
        (0x3200, 29392),
        (0xAC00, 11183),
        (0xF900, 352),
        (0xFE30, 32),
        (0xFF00, 240),
        (0x20000, 0xA6D7),
        (0x2F800, 0x21E),
    ]
    .iter()
    .any(|&(start, length)| c >= start && c < start + length + extra)
    {
        return true;
    }
    let punctuation = if previous {
        "([\"'#$/-`{"
    } else {
        ")].,;:?'!\"%*-/}"
    };
    punctuation.bytes().any(|p| c == u32::from(p))
        || !previous
            && if mac {
                unicode::SmartReplaceIsPunctuation(c)
            } else {
                unicode::IsPunct(c as i32)
            }
}

#[cfg(test)]
mod tests {
    use super::IsCharacterSmartReplaceExempt as exempt;

    #[test]
    fn cf_and_icu_differ_at_the_last_code_point() {
        for (start, length) in [(0x1100, 256), (0x20000, 0xa6d7)] {
            let end = start + length;
            assert!(exempt(end - 1, true, true));
            assert!(!exempt(end, true, true));
            assert!(exempt(end, true, false));
            assert!(!exempt(end + 1, true, false));
        }
    }

    #[test]
    fn punctuation_is_directional_and_cjk_and_whitespace_are_exempt() {
        for mac in [false, true] {
            for unit in [0x20, 0xa0, 0x2029, 0x4e2d] {
                assert!(exempt(unit, true, mac));
                assert!(exempt(unit, false, mac));
            }
            assert!(exempt(40, true, mac));
            assert!(!exempt(41, true, mac));
            assert!(exempt(41, false, mac));
            assert!(!exempt(97, false, mac));
        }
    }
}
