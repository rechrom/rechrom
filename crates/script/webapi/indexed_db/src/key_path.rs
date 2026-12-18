//! IDBKeyPath (third_party/blink/renderer/modules/indexeddb/idb_key_path.cc
//! at 6c1d401f): null, a string or an array of strings, and its validity.

/// IDBKeyPath's three forms (mojom::IDBKeyPathType Null / String / Array).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum IDBKeyPath {
    #[default]
    Null,
    /// A (possibly empty) dotted identifier path, UTF-16.
    String(Vec<u16>),
    Array(Vec<Vec<u16>>),
}

impl IDBKeyPath {
    pub fn IsNull(&self) -> bool {
        matches!(self, IDBKeyPath::Null)
    }

    /// IDBKeyPath::IsValid (idb_key_path.cc:98-116): a valid string key
    /// path, or a non-empty array of them.
    pub fn IsValid(&self) -> bool {
        match self {
            IDBKeyPath::Null => false,
            IDBKeyPath::String(path) => IsValidKeyPathString(path),
            IDBKeyPath::Array(paths) => {
                !paths.is_empty() && paths.iter().all(|path| IsValidKeyPathString(path))
            }
        }
    }

    /// The path's components for a string key path (IDBParseKeyPath,
    /// idb_key_path.cc:57-84); the empty path has none.
    pub fn Components(path: &[u16]) -> Vec<&[u16]> {
        if path.is_empty() {
            return Vec::new();
        }
        path.split(|unit| *unit == u16::from(b'.')).collect()
    }
}

/// IdentifierStart / IdentifierPart (idb_key_path.cc:19-55, ECMAScript
/// IdentifierName). Blink tests the Unicode general categories through ICU
/// (Lu Ll Lt Lm Lo Nl, plus Mn Mc Nd Pc for a part); Rust's std exposes no
/// general category, so the alphabetic / numeric properties stand in, with
/// any other non-ASCII, non-space, non-control code point accepted as a part
/// (combining marks, connector punctuation).
fn IsIdentifierStart(c: char) -> bool {
    c == '$' || c == '_' || c.is_alphabetic()
}

fn IsIdentifierPart(c: char) -> bool {
    IsIdentifierStart(c)
        || c.is_numeric()
        || c == '\u{200C}'
        || c == '\u{200D}'
        || (!c.is_ascii() && !c.is_whitespace() && !c.is_control())
}

fn IsIdentifier(units: &[u16]) -> bool {
    let mut chars = char::decode_utf16(units.iter().copied());
    match chars.next() {
        Some(Ok(first)) if IsIdentifierStart(first) => {}
        _ => return false,
    }
    chars.all(|c| matches!(c, Ok(c) if IsIdentifierPart(c)))
}

/// IDBIsValidKeyPath (idb_key_path.cc:86-96): the empty string, or
/// identifiers joined by '.'.
pub fn IsValidKeyPathString(path: &[u16]) -> bool {
    path.is_empty() || IDBKeyPath::Components(path).into_iter().all(IsIdentifier)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn validates_key_paths() {
        assert!(IsValidKeyPathString(&units("")));
        assert!(IsValidKeyPathString(&units("a.b_c.$d")));
        assert!(!IsValidKeyPathString(&units("a..b")));
        assert!(!IsValidKeyPathString(&units("1a")));
        assert!(!IsValidKeyPathString(&units("a b")));
        assert!(!IDBKeyPath::Array(Vec::new()).IsValid());
        assert!(IDBKeyPath::Array(vec![units("a"), units("b.c")]).IsValid());
    }
}
