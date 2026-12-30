//! Blink TextResourceDecoder. A BOM overrides the HTTP charset, which
//! overrides an HTML meta declaration.
use crate::parser::html_meta_charset_parser::HTMLMetaCharsetParser;
use dom::document_metadata::DocumentTextEncoding;
use foundation::text_codec::{Decoder, TextEncoding};
use std::{io, ops::ControlFlow};

pub(crate) struct TextDecoder {
    encoding: TextEncoding,
    codec: Option<Decoder>,
    prefix: Vec<u8>,
    meta: Option<Box<HTMLMetaCharsetParser>>,
}

impl TextDecoder {
    pub(crate) fn new(label: &str) -> io::Result<Self> {
        Self::with_encoding(TextEncoding::resource(label), None)
    }

    // html/parser/text_resource_decoder_builder.cc:161-167. Only a valid
    // explicit charset suppresses HTML meta detection.
    pub(crate) fn new_html(label: &str) -> io::Result<Self> {
        let encoding = TextEncoding::resource_label(label);
        let meta = encoding
            .is_none()
            .then(|| Box::new(HTMLMetaCharsetParser::new()));
        Self::with_encoding(encoding.unwrap_or(TextEncoding::UTF8), meta)
    }

    fn with_encoding(
        encoding: TextEncoding,
        meta: Option<Box<HTMLMetaCharsetParser>>,
    ) -> io::Result<Self> {
        Ok(Self {
            encoding,
            meta,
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
                self.meta = None;
            }
        }
        // html/parser/text_resource_decoder.cc:101-128,297-320,412-429.
        // Scan each chunk before decoding it, without blocking streaming
        // parsing while a declaration is still incomplete.
        if let Some(meta) = &mut self.meta {
            if let ControlFlow::Break(found) = meta.CheckForMetaCharset(input) {
                self.meta = None;
                if let Some(encoding) = found {
                    self.encoding = if encoding.name() == "x-user-defined" {
                        TextEncoding::WINDOWS1252
                    } else {
                        encoding.output()
                    };
                    self.codec = None;
                }
            } else if eof {
                self.meta = None;
            }
        }
        if self.codec.is_none() {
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
