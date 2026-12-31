#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

use super::literal_buffer::UCharLiteralBuffer;
use foundation::BlinkString;

// cpp: html/parser/html_parser_idioms.h:12-12
pub const kAttributePrealloc: usize = 10;

// cpp: html/parser/html_parser_idioms.h:14-19
pub fn IsHTMLSpace<CharType: Copy + Into<u32>>(character: CharType) -> bool {
    let character = character.into();
    character <= u32::from(b' ') && matches!(character, 0x20 | 0x0A | 0x09 | 0x0D | 0x0C)
}

// cpp: html/parser/html_parser_idioms.h:21-21
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum CharacterWidth {
    kLikely8Bit,
    kForce8Bit,
    kForce16Bit,
}

// cpp: html/parser/html_parser_idioms.h:23-25
pub fn AttemptStaticStringCreationLChar(characters: &[u8]) -> BlinkString {
    BlinkString::from_latin1(characters)
}

// cpp: html/parser/html_parser_idioms.h:27-34
pub fn AttemptStaticStringCreationUChar(characters: &[u16], width: CharacterWidth) -> BlinkString {
    if width == CharacterWidth::kLikely8Bit {
        return BlinkString::Create8BitIfPossible(characters);
    }
    if width == CharacterWidth::kForce8Bit {
        debug_assert!(characters.iter().all(|character| *character <= 0xff));
        return BlinkString::Make8BitFrom16BitSource(characters);
    }
    BlinkString::from_utf16(characters)
}

// cpp: html/parser/html_parser_idioms.h:36-41
pub fn AttemptStaticStringCreationBuffer<const INLINE: usize>(
    buffer: &UCharLiteralBuffer<INLINE>,
) -> BlinkString {
    AttemptStaticStringCreationUChar(
        buffer.as_slice(),
        if buffer.Is8Bit() {
            CharacterWidth::kForce8Bit
        } else {
            CharacterWidth::kForce16Bit
        },
    )
}

// cpp: html/parser/html_parser_idioms.cc:322-372
fn ExtractCharset(mut value: &str) -> Option<&str> {
    const KEY: &[u8] = b"charset";
    while let Some(pos) = value
        .as_bytes()
        .windows(KEY.len())
        .position(|s| s.eq_ignore_ascii_case(KEY))
    {
        value = value[pos + KEY.len()..].trim_start_matches(|c| c <= ' ');
        let Some(rest) = value.strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start_matches(|c| c <= ' ');
        if let Some(quote @ ('"' | '\'')) = rest.chars().next() {
            return rest[1..].split_once(quote).map(|(label, _)| label);
        }
        return rest
            .split(|c| c <= ' ' || matches!(c, '"' | '\'' | ';'))
            .next();
    }
    None
}

// cpp: html/parser/html_parser_idioms.cc:380-411
pub(crate) fn EncodingFromMetaAttributes(
    attributes: &[super::html_token::Attribute],
) -> Option<foundation::text_codec::TextEncoding> {
    use foundation::text_codec::TextEncoding;
    let get = |name: &str| {
        attributes
            .iter()
            .find(|a| {
                a.NameBuffer()
                    .as_slice()
                    .iter()
                    .copied()
                    .eq(name.encode_utf16())
            })
            .map(|a| a.Value().Utf8())
    };
    if let Some(label) = get("charset") {
        return TextEncoding::for_label(label.as_bytes());
    }
    if !get("http-equiv")?.eq_ignore_ascii_case("content-type") {
        return None;
    }
    TextEncoding::for_label(ExtractCharset(&get("content")?)?.as_bytes())
}
