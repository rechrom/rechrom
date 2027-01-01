// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: ui/events/keycodes/dom/keycode_converter.cc:306-345,400-474.
// Tables: ui/events/keycodes/dom/dom_code_data.inc:89-754;
// ui/events/keycodes/dom/dom_key_data.inc:32-538.
// The shared tables work independently of the current host event.
// Pointer/gesture transactions can bind the same KeyboardEventManager
// without inventing an empty keyboard event or discarding key identity.

use super::keycode_data::{CODEPOINT, DOM_CODES, DOM_KEYS, SYMBOLIC};

/// ui::KeycodeConverter as KeyboardEvent (keyboard_event.cc:117-120) and
/// KeyboardEventManager (keyboard_event_manager.cc:253-254) read it, with the
/// current host event's exact string pair.
///
/// The host boundary already carries the standardized UI Events `key` and
/// `code` strings. `KeyEvent::ToWebEvent` converts those strings with
/// Chromium's dom_code_data/dom_key_data values; this owner retains the exact
/// inverse pair for the same WebKeyboardEvent. The source mapping also handles
/// keys outside that event, so a mouse/gesture binding needs no fabricated key
/// (`KeycodeConverter::default()`).
// Source: ui/events/keycodes/dom/keycode_converter.cc:319-345,429-474.
#[derive(Default)]
pub struct KeycodeConverter {
    dom_code: i32,
    code: String,
    dom_key: u32,
    key: String,
}

impl KeycodeConverter {
    /// The converter of one host key event: its WebKeyboardEvent's
    /// `dom_code` / `dom_key` and the host's `code` / `key` strings.
    pub fn new(dom_code: i32, code: String, dom_key: u32, key: String) -> Self {
        Self {
            dom_code,
            code,
            dom_key,
            key,
        }
    }

    // Source: keycode_converter.cc:319-345 (KeycodeConverter::DomCodeToCodeString).
    pub fn DomCodeToCodeString(&self, dom_code: i32) -> String {
        if dom_code != 0 && dom_code == self.dom_code {
            self.code.clone()
        } else {
            DomCodeToCodeString(dom_code)
        }
    }

    // Source: keycode_converter.cc:429-448 (KeycodeConverter::DomKeyToKeyString).
    pub fn DomKeyToKeyString(&self, dom_key: u32) -> String {
        if dom_key != 0 && dom_key == self.dom_key {
            self.key.clone()
        } else {
            DomKeyToKeyString(dom_key)
        }
    }

    // Source: keycode_converter.cc:462-474 (KeycodeConverter::IsDomKeyForModifier).
    pub fn IsDomKeyForModifier(&self, dom_key: u32) -> bool {
        matches!(
            dom_key,
            value if value == SYMBOLIC | 0x0101 // Accel
                || value == SYMBOLIC | 0x0102 // Alt
                || value == SYMBOLIC | 0x0103 // AltGraph
                || value == SYMBOLIC | 0x0104 // CapsLock
                || value == SYMBOLIC | 0x0105 // Control
                || value == SYMBOLIC | 0x0106 // Fn
                || value == SYMBOLIC | 0x0107 // FnLock
                || value == SYMBOLIC | 0x0108 // Hyper
                || value == SYMBOLIC | 0x0109 // Meta
                || value == SYMBOLIC | 0x010a // NumLock
                || value == SYMBOLIC | 0x010c // ScrollLock
                || value == SYMBOLIC | 0x010d // Shift
                || value == SYMBOLIC | 0x010e // Super
                || value == SYMBOLIC | 0x010f // Symbol
                || value == SYMBOLIC | 0x0110 // SymbolLock
                || value == SYMBOLIC | 0x0111 // ShiftLevel5
        )
    }

    /// `dom_key == ui::DomKey::ESCAPE` (dom_key_data.inc).
    pub fn IsEscapeDomKey(&self, dom_key: u32) -> bool {
        const CODEPOINT: u32 = 1 << 22;
        dom_key == CODEPOINT | 0x001b
    }
}

// The host provides UI Events strings. Keep Chromium's names and numeric
// values together, sorted by name, with one case-sensitive lookup for both.
fn Lookup(table: &[(&str, u32)], name: &str) -> u32 {
    match table.binary_search_by(|(candidate, _)| (*candidate).cmp(name)) {
        Ok(index) => table[index].1,
        Err(_) => 0,
    }
}

pub(crate) fn WebDomCode(code: &str) -> i32 {
    Lookup(DOM_CODES, code) as i32
}

pub(crate) fn WebDomKey(key: &str) -> u32 {
    // Named keys are all multi-character. A single Unicode scalar, including
    // a supplementary character, carries the DomKey code point tag.
    let mut chars = key.chars();
    let Some(first) = chars.next() else { return 0 };
    if chars.as_str().is_empty() {
        return CODEPOINT | first as u32;
    }
    Lookup(DOM_KEYS, key)
}

// Keep the reverse lookup logarithmic without storing a second copy
// of each mapping. Only row numbers are emitted, sorted at compile time.
const fn ValueIndex<const N: usize>(rows: &[(&str, u32)]) -> [u16; N] {
    assert!(rows.len() == N && N <= u16::MAX as usize);
    let mut order = [0; N];
    let mut i = 0;
    while i < N {
        let mut j = i;
        while j > 0 && rows[order[j - 1] as usize].1 > rows[i].1 {
            order[j] = order[j - 1];
            j -= 1;
        }
        order[j] = i as u16;
        i += 1;
    }
    order
}

fn NameForValue(rows: &'static [(&str, u32)], order: &[u16], value: u32) -> Option<&'static str> {
    let i = order
        .binary_search_by_key(&value, |&row| rows[row as usize].1)
        .ok()?;
    Some(rows[order[i] as usize].0)
}

pub fn DomCodeToCodeString(code: i32) -> String {
    static ORDER: [u16; DOM_CODES.len()] = ValueIndex(DOM_CODES);
    NameForValue(DOM_CODES, &ORDER, code as u32)
        .unwrap_or_default()
        .into()
}

pub fn DomKeyToKeyString(key: u32) -> String {
    static ORDER: [u16; DOM_KEYS.len()] = ValueIndex(DOM_KEYS);
    const TYPE_MASK: u32 = SYMBOLIC | CODEPOINT;
    if key & TYPE_MASK == TYPE_MASK {
        return "Dead".into();
    }
    // Named controls (Enter, Tab, etc.) take precedence over their scalar.
    if let Some(name) = NameForValue(DOM_KEYS, &ORDER, key) {
        return name.into();
    }
    if key & TYPE_MASK == CODEPOINT {
        return char::from_u32(key & (SYMBOLIC - 1))
            .map(|c| c.to_string())
            .unwrap_or_default();
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_sorted_and_resolve_to_their_source_values() {
        for table in [DOM_CODES, DOM_KEYS] {
            assert!(table.windows(2).all(|pair| pair[0].0 < pair[1].0));
        }
        for &(name, value) in DOM_CODES {
            assert_eq!(WebDomCode(name) as u32, value, "{name}");
            assert_eq!(DomCodeToCodeString(value as i32), name);
        }
        for &(name, value) in DOM_KEYS {
            assert!(name.chars().count() > 1);
            assert_eq!(WebDomKey(name), value, "{name}");
            assert_eq!(DomKeyToKeyString(value), name);
        }
    }

    #[test]
    fn physical_codes_named_keys_and_unicode_remain_distinct() {
        assert_eq!(DomCodeToCodeString(-1), "");
        assert_eq!(DomKeyToKeyString(0), "");
        assert_eq!(DomKeyToKeyString(CODEPOINT | SYMBOLIC | 0x301), "Dead");
        assert_eq!(DomKeyToKeyString(CODEPOINT | 0x1f980), "🦀");
        assert_eq!(DomKeyToKeyString(CODEPOINT | 0xd800), "");
        assert_eq!(WebDomCode("KeyA"), 0x070004);
        assert_eq!(WebDomCode("keyA"), 0);
        assert_eq!(WebDomCode(""), 0);
        assert_eq!(WebDomKey("a"), CODEPOINT | 97);
        assert_eq!(WebDomKey("界"), CODEPOINT | '界' as u32);
        assert_eq!(WebDomKey("🦀"), CODEPOINT | 0x1f980);
        assert_eq!(WebDomKey("Enter"), CODEPOINT | 13);
        assert_eq!(WebDomKey("Dead"), SYMBOLIC | CODEPOINT | 0xffff);
        assert_eq!(WebDomKey("Unidentified"), SYMBOLIC | 1);
        for unknown in ["", "enter", "KeyA", "e\u{301}"] {
            assert_eq!(WebDomKey(unknown), 0);
        }
    }
}
