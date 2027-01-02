//! Scan the first strong character directly in the borrowed WTF string.
use foundation::{StringView, TextDirection};

const U_LEFT_TO_RIGHT: u8 = 0;
const U_RIGHT_TO_LEFT: u8 = 1;
const U_RIGHT_TO_LEFT_ARABIC: u8 = 13;

// cpp: third_party/blink/renderer/platform/text/bidi_paragraph.cc:49-104
pub fn BaseDirectionForString(
    text: &StringView,
    stop_at: Option<fn(u16) -> bool>,
) -> Option<TextDirection> {
    let units = text.Span16();
    let mut i = 0;
    while i < units.len() {
        let mut ch = u32::from(units[i]);
        i += 1;
        if (0xD800..=0xDBFF).contains(&ch) && i < units.len() {
            let trail = u32::from(units[i]);
            if (0xDC00..=0xDFFF).contains(&trail) {
                ch = 0x10000 + ((ch - 0xD800) << 10) + (trail - 0xDC00);
                i += 1;
            }
        }
        let bidi_class = crate::unicode_data::BidiClass(ch);
        match bidi_class {
            U_LEFT_TO_RIGHT => return Some(TextDirection::kLtr),
            U_RIGHT_TO_LEFT | U_RIGHT_TO_LEFT_ARABIC => return Some(TextDirection::kRtl),
            _ => {}
        }
        if stop_at.is_some_and(|predicate| predicate(ch as u16)) {
            break;
        }
    }
    None
}
