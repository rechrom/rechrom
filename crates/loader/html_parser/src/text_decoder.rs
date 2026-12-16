//! Incremental text decoding for the document parser's byte input boundary
//! (Blink TextResourceDecoder over WTF::TextCodecUTF8 / TextCodecLatin1).
//! Decoding never fails on bytes: an invalid sequence becomes U+FFFD
//! (text_codec_utf8.cc, `HandleError` with kReplacementCharacter), and an
//! unknown encoding label falls back to the default encoding, as
//! TextResourceDecoder does for an invalid WTF::TextEncoding.
use std::io;
pub(crate) struct TextDecoder {
    windows1252: bool,
    prefix_checked: bool,
    pending: Vec<u8>,
}

/// The WHATWG Encoding Standard labels of windows-1252
/// (TextCodecLatin1::RegisterEncodingNames, text_codec_latin1.cc).
pub(crate) fn IsWindows1252Label(label: &str) -> bool {
    matches!(
        label,
        "ansi_x3.4-1968"
            | "ascii"
            | "cp1252"
            | "cp819"
            | "csisolatin1"
            | "ibm819"
            | "iso-8859-1"
            | "iso-ir-100"
            | "iso8859-1"
            | "iso88591"
            | "iso_8859-1"
            | "iso_8859-1:1987"
            | "l1"
            | "latin1"
            | "latin-1"
            | "us-ascii"
            | "windows-1252"
            | "x-cp1252"
    )
}

impl TextDecoder {
    pub(crate) fn new(label: &str) -> io::Result<Self> {
        let label = label
            .trim()
            .trim_matches(|c| c == '"' || c == '\'')
            .to_ascii_lowercase();
        // An unsupported or unknown label is not a navigation failure: the
        // decoder keeps the default encoding (TextResourceDecoder's
        // DefaultEncoding when the response's TextEncoding is invalid).
        let windows1252 = IsWindows1252Label(&label);
        Ok(Self {
            windows1252,
            prefix_checked: windows1252,
            pending: vec![],
        })
    }
    pub(crate) fn Encoding(&self) -> dom::document_metadata::DocumentTextEncoding {
        if self.windows1252 {
            dom::document_metadata::DocumentTextEncoding::Windows1252
        } else {
            dom::document_metadata::DocumentTextEncoding::UTF8
        }
    }
    pub(crate) fn append(&mut self, bytes: &[u8], eof: bool) -> io::Result<String> {
        if self.windows1252 {
            const C1: [u16; 32] = [
                0x20ac, 0xfffd, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030,
                0x0160, 0x2039, 0x0152, 0xfffd, 0x017d, 0xfffd, 0xfffd, 0x2018, 0x2019, 0x201c,
                0x201d, 0x2022, 0x2013, 0x2014, 0x02dc, 0x2122, 0x0161, 0x203a, 0x0153, 0xfffd,
                0x017e, 0x0178,
            ];
            return Ok(bytes
                .iter()
                .map(|&b| {
                    char::from_u32(if (0x80..=0x9f).contains(&b) {
                        u32::from(C1[usize::from(b - 0x80)])
                    } else {
                        u32::from(b)
                    })
                    .unwrap()
                })
                .collect());
        }
        self.pending.extend_from_slice(bytes);
        if !self.prefix_checked {
            let bom = [0xef, 0xbb, 0xbf];
            if self.pending.len() < 3 && bom.starts_with(&self.pending) && !eof {
                return Ok(String::new());
            }
            if self.pending.starts_with(&bom) {
                self.pending.drain(..3);
            }
            self.prefix_checked = true;
        }
        // TextCodecUTF8::Decode: each maximal invalid subpart becomes one
        // U+FFFD; an incomplete trailing sequence waits for more bytes, and
        // at the end of the data it is replaced too.
        let mut decoded = String::with_capacity(self.pending.len());
        let mut rest: &[u8] = &self.pending;
        loop {
            match std::str::from_utf8(rest) {
                Ok(text) => {
                    decoded.push_str(text);
                    rest = &[];
                    break;
                }
                Err(error) => {
                    let (valid, after) = rest.split_at(error.valid_up_to());
                    decoded.push_str(std::str::from_utf8(valid).unwrap());
                    match error.error_len() {
                        Some(length) => {
                            decoded.push('\u{FFFD}');
                            rest = &after[length..];
                        }
                        None if eof => {
                            decoded.push('\u{FFFD}');
                            rest = &[];
                            break;
                        }
                        None => {
                            rest = after;
                            break;
                        }
                    }
                }
            }
        }
        let consumed = self.pending.len() - rest.len();
        self.pending.drain(..consumed);
        Ok(decoded)
    }
}
