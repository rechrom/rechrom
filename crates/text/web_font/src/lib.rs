//! Default WOFF and WOFF2 codecs and the standalone web font decoder.
#![allow(non_snake_case)]

use std::io;
pub use web_font_base::IWebFontEngine;

fn invalid_font() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid web font")
}

pub struct WebFontEngine;

impl IWebFontEngine for WebFontEngine {
    fn Decode(&self, bytes: Vec<u8>) -> io::Result<Vec<u8>> {
        if bytes.starts_with(b"wOFF") {
            wuff::decompress_woff1(&bytes).map_err(|_| invalid_font())
        } else if bytes.starts_with(b"wOF2") {
            wuff::decompress_woff2(&bytes).map_err(|_| invalid_font())
        } else {
            Ok(bytes)
        }
    }
}

/// Resource loading owns admission and sanitization for every backend.
// cpp: web_font/web_font_decoder.cc:43-55
#[derive(Clone)]
pub struct WebFontDecoder {
    engine: Option<std::sync::Arc<dyn IWebFontEngine>>,
}

impl Default for WebFontDecoder {
    fn default() -> Self {
        Self::new(Some(std::sync::Arc::new(WebFontEngine)))
    }
}

impl WebFontDecoder {
    /// None disables web fonts, including uncompressed binary FontFace input.
    pub fn new(engine: Option<std::sync::Arc<dyn IWebFontEngine>>) -> Self {
        Self { engine }
    }

    pub fn Decode(&self, bytes: Vec<u8>) -> io::Result<Vec<u8>> {
        web_font_base::DecodeWithEngine(self.engine.as_deref(), bytes)
    }
}

pub fn DecodeWebFont(bytes: Vec<u8>) -> io::Result<Vec<u8>> {
    WebFontDecoder::default().Decode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_opentype_and_rejects_invalid_input() {
        assert!(DecodeWebFont(vec![]).is_err());
        assert!(DecodeWebFont(b"not a font".to_vec()).is_err());
        let path = "/System/Library/Fonts/Supplemental/Arial.ttf";
        if let Ok(bytes) = std::fs::read(path) {
            let decoded = DecodeWebFont(bytes).unwrap();
            assert_eq!(&decoded[..4], &[0, 1, 0, 0]);
        }
    }

    #[test]
    fn rejects_out_of_bounds_sfnt_table() {
        let mut bytes = vec![0; 28];
        bytes[..4].copy_from_slice(&[0, 1, 0, 0]);
        bytes[4..6].copy_from_slice(&1_u16.to_be_bytes());
        bytes[12..16].copy_from_slice(b"head");
        bytes[20..24].copy_from_slice(&24_u32.to_be_bytes());
        bytes[24..28].copy_from_slice(&100_u32.to_be_bytes());
        assert!(DecodeWebFont(bytes).is_err());
    }
}
