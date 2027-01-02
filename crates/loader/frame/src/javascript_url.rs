//! LocalDOMWindow::CheckAndGetJavascriptUrl. A single immutable string
//! supplies policy checks, violation samples and the subsequent script.
//! Compute each requested digest once across all enforced and report-only
//! policies. No hash is computed for an ordinary URL without hash sources.
use sha2::{Digest, Sha256, Sha384, Sha512};
use std::cell::OnceCell;
use weborigin::content_security_policy::CSPInlineNavigation;

pub struct DecodedJavaScriptURL {
    url: String,
    sha256: OnceCell<[u8; 32]>,
    sha384: OnceCell<[u8; 48]>,
    sha512: OnceCell<[u8; 64]>,
}

impl CSPInlineNavigation for DecodedJavaScriptURL {
    fn DecodedURL(&self) -> &str {
        &self.url
    }
    fn Sha256(&self) -> &[u8; 32] {
        self.sha256
            .get_or_init(|| Sha256::digest(self.url.as_bytes()).into())
    }
    fn Sha384(&self) -> &[u8; 48] {
        self.sha384
            .get_or_init(|| Sha384::digest(self.url.as_bytes()).into())
    }
    fn Sha512(&self) -> &[u8; 64] {
        self.sha512
            .get_or_init(|| Sha512::digest(self.url.as_bytes()).into())
    }
}

/// DecodeURLEscapeSequences(url, DecodeURLMode::kUTF8OrIsomorphic) of a
/// javascript: URL (LocalDOMWindow::CheckAndGetJavascriptUrl and
/// AllowInlineJavascriptUrl, local_dom_window.cc): percent escapes decoded as
/// UTF-8, or byte-per-character when the decoded bytes are not UTF-8.
pub fn DecodeJavaScriptURL(url: &str) -> DecodedJavaScriptURL {
    let bytes = url.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2])) {
                decoded.push((high * 16 + low) as u8);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    let url = String::from_utf8(decoded)
        .unwrap_or_else(|error| error.into_bytes().iter().map(|&b| b as char).collect());
    DecodedJavaScriptURL {
        url,
        sha256: OnceCell::new(),
        sha384: OnceCell::new(),
        sha512: OnceCell::new(),
    }
}
