//! The text-transform case and width mapping ComputedStyle::ApplyTextTransform
//! applies (WTF CaseMap upper/lower with the Turkic and Azeri special cases,
//! word capitalization, full-width and full-size-kana conversion). Chromium
//! calls it directly from ComputedStyle; there is no embedder service.
// cpp: third_party/blink/renderer/core/style/computed_style.cc ApplyTextTransform
// cpp: third_party/blink/renderer/platform/wtf/text/case_map.cc

#![allow(non_snake_case)]

use style_values::ETextTransform;

/// Transforms UTF-16 `text` and reports each point where the source→target
/// length delta changes as `(source, target)` offsets (TextOffsetMap entries).
pub fn TransformText(
    transform: ETextTransform,
    locale: &str,
    text: &[u16],
    previous_character: u16,
    mut append_offset: impl FnMut(usize, usize),
) -> Vec<u16> {
    let has = |flag: ETextTransform| (transform & flag) != ETextTransform::kNone;
    let capitalize = has(ETextTransform::kCapitalize);
    let mut at_word_start = char::from_u32(u32::from(previous_character))
        .is_none_or(|character| !word_character(character));
    let mut source_offset = 0;
    let mut previous_delta = 0isize;
    let mut output = Vec::with_capacity(text.len());
    for decoded in char::decode_utf16(text.iter().copied()) {
        let (character, source_length) = match decoded {
            Ok(character) => (character, character.len_utf16()),
            Err(_) => (char::REPLACEMENT_CHARACTER, 1),
        };
        let mut transformed = if capitalize && at_word_start && word_character(character) {
            character.to_uppercase().collect::<std::string::String>()
        } else {
            case_char(character, transform, locale)
        };
        if has(ETextTransform::kFullWidth) {
            transformed = transformed.chars().map(full_width).collect();
        }
        if has(ETextTransform::kFullSizeKana) {
            transformed = transformed.chars().map(full_size_kana).collect();
        }
        output.extend(transformed.encode_utf16());
        source_offset += source_length;
        let target_offset = output.len();
        let delta = target_offset as isize - source_offset as isize;
        if delta != previous_delta {
            append_offset(source_offset, target_offset);
            previous_delta = delta;
        }
        at_word_start = !word_character(character);
    }
    output
}
fn full_width(character: char) -> char {
    match character {
        ' ' => '\u{3000}',
        '!'..='~' => char::from_u32(character as u32 + 0xfee0).unwrap_or(character),
        _ => character,
    }
}

fn full_size_kana(character: char) -> char {
    match character {
        'ぁ' => 'あ',
        'ぃ' => 'い',
        'ぅ' => 'う',
        'ぇ' => 'え',
        'ぉ' => 'お',
        'っ' => 'つ',
        'ゃ' => 'や',
        'ゅ' => 'ゆ',
        'ょ' => 'よ',
        'ゎ' => 'わ',
        'ァ' => 'ア',
        'ィ' => 'イ',
        'ゥ' => 'ウ',
        'ェ' => 'エ',
        'ォ' => 'オ',
        'ッ' => 'ツ',
        'ャ' => 'ヤ',
        'ュ' => 'ユ',
        'ョ' => 'ヨ',
        'ヮ' => 'ワ',
        _ => character,
    }
}

fn case_char(character: char, transform: ETextTransform, locale: &str) -> std::string::String {
    let turkic = locale
        .split(['-', '_'])
        .next()
        .is_some_and(|language| matches!(language.to_ascii_lowercase().as_str(), "tr" | "az"));
    if (transform & ETextTransform::kUppercase) != ETextTransform::kNone {
        if turkic {
            match character {
                'i' => return "İ".to_owned(),
                'ı' => return "I".to_owned(),
                _ => {}
            }
        }
        character.to_uppercase().collect()
    } else if (transform & ETextTransform::kLowercase) != ETextTransform::kNone {
        if turkic {
            match character {
                'I' => return "ı".to_owned(),
                'İ' => return "i".to_owned(),
                _ => {}
            }
        }
        character.to_lowercase().collect()
    } else {
        character.to_string()
    }
}

fn word_character(character: char) -> bool {
    character.is_alphanumeric()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transform(value: &str, mode: ETextTransform, locale: &str) -> (std::string::String, Vec<(usize, usize)>) {
        let mut map = Vec::new();
        let text = TransformText(mode, locale, &value.encode_utf16().collect::<Vec<_>>(), 0, |s, t| map.push((s, t)));
        (std::string::String::from_utf16(&text).unwrap(), map)
    }

    #[test]
    fn unicode_case_mapping_reports_length_changes() {
        assert_eq!(transform("Straße", ETextTransform::kUppercase, "de"), ("STRASSE".into(), vec![(5, 6)]));
        assert_eq!(transform("Iİ", ETextTransform::kLowercase, "tr").0, "ıi");
    }

    #[test]
    fn capitalization_width_and_kana_are_composable() {
        let mode = ETextTransform::kCapitalize | ETextTransform::kFullWidth | ETextTransform::kFullSizeKana;
        assert_eq!(transform("hello ぁ", mode, "en").0, "Ｈｅｌｌｏ　あ");
    }
}
