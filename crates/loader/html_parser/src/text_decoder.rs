//! Blink TextResourceDecoder::CheckForBOM. A split byte order mark can
//! override the HTTP charset before the document consumes its first token.
use dom::document_metadata::DocumentTextEncoding;
use foundation::text_codec::{Decoder, TextEncoding};
use std::io;

pub(crate) struct TextDecoder {
    encoding: TextEncoding,
    codec: Option<Decoder>,
    prefix: Vec<u8>,
}

impl TextDecoder {
    pub(crate) fn new(label: &str) -> io::Result<Self> {
        Ok(Self {
            encoding: TextEncoding::resource(label),
            codec: None,
            prefix: Vec::new(),
        })
    }

    pub(crate) fn Encoding(&self) -> DocumentTextEncoding {
        if self.encoding == TextEncoding::UTF8 {
            DocumentTextEncoding::UTF8
        } else if self.encoding == TextEncoding::WINDOWS1252 {
            DocumentTextEncoding::Windows1252
        } else {
            DocumentTextEncoding::Other(self.encoding.name())
        }
    }

    pub(crate) fn append(&mut self, bytes: &[u8], eof: bool) -> io::Result<String> {
        let mut combined;
        let mut input = bytes;
        if self.codec.is_none() {
            if !self.prefix.is_empty() {
                combined = std::mem::take(&mut self.prefix);
                combined.extend_from_slice(bytes);
                input = &combined;
            }
            if !eof && matches!(input, [] | [0xef] | [0xef, 0xbb] | [0xff] | [0xfe]) {
                self.prefix.extend_from_slice(input);
                return Ok(String::new());
            }
            if let Some((encoding, skip)) = TextEncoding::sniff(input) {
                self.encoding = encoding;
                input = &input[skip..];
            }
            self.codec = Decoder::new(self.encoding, false);
            if self.codec.is_none() {
                self.encoding = TextEncoding::UTF8;
                self.codec = Decoder::new(self.encoding, false);
            }
        }
        self.codec
            .as_mut()
            .unwrap()
            .decode(input, eof)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "text decoder failed"))
    }
}

/// A complete stylesheet, script, or other text subresource follows the
/// same BOM and label rules as a streaming document.
pub fn DecodeTextResource(label: &str, input: &[u8]) -> io::Result<String> {
    TextDecoder::new(label)?.append(input, true)
}
