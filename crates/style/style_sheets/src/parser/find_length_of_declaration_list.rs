// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Portable path for find_length_of_declaration_list-inl.h:8-39,74-272.
//! Scan UTF-16 code units in place so the result is a tokenizer offset on
//! Wasm as well as native targets. Only a definite, non-nested block can be
//! skipped. Zero always sends the original input through the full grammar.
#![allow(non_snake_case)]

pub(super) fn FindLengthOfDeclarationList(text: &[u16]) -> u32 {
    let mut quote = 0;
    let mut parens = 0u8;
    for (index, &unit) in text.iter().enumerate() {
        let Ok(ch) = u8::try_from(unit) else { continue };
        if ch == b'\\' {
            return 0;
        }
        if quote != 0 {
            if ch == quote {
                quote = 0;
            } else if matches!(ch, b'\'' | b'"' | b'\n' | b'\r' | 0x0c) {
                return 0;
            }
            continue;
        }
        match ch {
            b'\'' | b'"' => quote = ch,
            b'/' if text.get(index + 1) == Some(&u16::from(b'*')) => return 0,
            b'[' | b']' | b'{' => return 0,
            b'}' => return if parens == 0 { index as u32 } else { 0 },
            b'(' if parens < 127 => parens += 1,
            b')' if parens > 0 => parens -= 1,
            b'(' | b')' => return 0,
            _ => {}
        }
    }
    0
}
