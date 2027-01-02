//! Attach the selected output codec only to non-UTF-8 entry lists.
use fileapi::form_data::{FormData, IFormEncoding};
use std::sync::Arc;
use text_codec::TextEncoding;

pub(super) fn EntryList(label: &str) -> FormData {
    match TextEncoding::for_form(label) {
        Some(encoding) if encoding != TextEncoding::UTF8 => {
            FormData::new(Arc::new(FormEncoding(encoding)))
        }
        _ => FormData::default(),
    }
}

struct FormEncoding(TextEncoding);

impl IFormEncoding for FormEncoding {
    fn Name(&self) -> &'static str {
        self.0.name()
    }

    fn Encode(&self, value: &str) -> Vec<u8> {
        if text_codec::LEGACY_FORM_ENCODING {
            return self.0.encode_legacy(value);
        }
        debug_assert!(self.0 == TextEncoding::WINDOWS1252);
        encode_windows_1252(value)
    }
}

// TextCodecLatin1::Encode: the windows-1252 C1 range is non-contiguous.
// Form submission uses decimal references for unencodable characters.
fn encode_windows_1252(value: &str) -> Vec<u8> {
    use std::io::Write;
    const C1: [u16; 32] = [
        0x20ac, 0x81, 0x201a, 0x192, 0x201e, 0x2026, 0x2020, 0x2021,
        0x2c6, 0x2030, 0x160, 0x2039, 0x152, 0x8d, 0x17d, 0x8f,
        0x90, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014,
        0x2dc, 0x2122, 0x161, 0x203a, 0x153, 0x9d, 0x17e, 0x178,
    ];
    let mut out = Vec::with_capacity(value.len());
    for c in value.chars() {
        let cp = c as u32;
        if matches!(cp, 0..=0x7f | 0xa0..=0xff) {
            out.push(cp as u8);
        } else if let Some(index) = C1.iter().position(|&n| u32::from(n) == cp) {
            out.push(0x80 + index as u8);
        } else {
            write!(out, "&#{cp};").unwrap();
        }
    }
    out
}
