//! UniversalGlobalScope::btoa / atob (core/frame/universal_global_scope.cc:
//! 23-62) over WTF Base64Encode and Base64Decode with
//! Base64DecodePolicy::kForgiving (wtf/text/base64.cc, the HTML
//! forgiving-base64 decode).

use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn InvalidCharacter(message: &str) -> IDLException {
    IDLException::DOMException {
        name: "InvalidCharacterError".into(),
        message: message.into(),
    }
}

/// The Latin-1 bytes of `value`, or `None` when a code unit is above
/// U+00FF (String::ContainsOnlyLatin1OrEmpty).
fn Latin1(value: &DOMString) -> Option<Vec<u8>> {
    value
        .ToUnits()
        .into_iter()
        .map(|unit| u8::try_from(unit).ok())
        .collect()
}

/// WTF Base64Encode (padding with '=').
fn Encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { ALPHABET[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { ALPHABET[n as usize & 63] as char } else { '=' });
    }
    out
}

/// WTF Base64Decode with kForgiving: ASCII whitespace is removed; a length
/// divisible by 4 may end in one or two '='; a remaining length of 1 mod 4
/// or any character outside the alphabet fails; leftover bits must be
/// discarded (the forgiving algorithm ignores them).
fn DecodeForgiving(input: &[u8]) -> Option<Vec<u8>> {
    let mut data: Vec<u8> = input
        .iter()
        .copied()
        .filter(|c| !matches!(c, b'\t' | b'\n' | b'\x0c' | b'\r' | b' '))
        .collect();
    if data.len() % 4 == 0 {
        if data.ends_with(b"==") {
            data.truncate(data.len() - 2);
        } else if data.ends_with(b"=") {
            data.truncate(data.len() - 1);
        }
    }
    if data.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(data.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for c in data {
        let value = ALPHABET.iter().position(|&a| a == c)? as u32;
        buffer = buffer << 6 | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// UniversalGlobalScope::btoa (universal_global_scope.cc:23-38).
pub fn Btoa(value: &DOMString) -> IDLResult<DOMString> {
    let Some(bytes) = Latin1(value) else {
        return Err(InvalidCharacter(
            "The string to be encoded contains characters outside of the Latin1 range.",
        ));
    };
    Ok(DOMString::Text(Encode(&bytes)))
}

/// UniversalGlobalScope::atob (universal_global_scope.cc:40-62): the
/// decoded bytes as a Latin-1 string.
pub fn Atob(value: &DOMString) -> IDLResult<DOMString> {
    let Some(bytes) = Latin1(value) else {
        return Err(InvalidCharacter(
            "The string to be decoded contains characters outside of the Latin1 range.",
        ));
    };
    let Some(decoded) = DecodeForgiving(&bytes) else {
        return Err(InvalidCharacter("The string to be decoded is not correctly encoded."));
    };
    Ok(DOMString::Text(decoded.into_iter().map(char::from).collect()))
}
