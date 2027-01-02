//! Blink TextEncoding / TextCodec. The registry owns WHATWG labels, while
//! each decoder owns its stream. No locale or document state is shared.
use encoding_rs::{Encoding, UTF_16BE, UTF_16LE, UTF_8, WINDOWS_1252};

pub const LEGACY_FORM_ENCODING: bool = web_capabilities::WEB_MODULES.legacy_form_encoding.is_some();

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct TextEncoding(&'static Encoding);

impl TextEncoding {
    pub const UTF8: Self = Self(UTF_8);
    pub const WINDOWS1252: Self = Self(WINDOWS_1252);

    pub fn for_label(label: &[u8]) -> Option<Self> {
        Encoding::for_label_no_replacement(label).map(Self)
    }

    /// TextEncoding.cc:93-96. Submission and entry-list construction
    /// must agree on the same set of available output codecs.
    pub fn for_form(label: &str) -> Option<Self> {
        let encoding = Self::for_label(label.as_bytes())?.output();
        (encoding == Self::UTF8 || encoding == Self::WINDOWS1252 || LEGACY_FORM_ENCODING)
            .then_some(encoding)
    }

    pub fn resource(label: &str) -> Self {
        Self::resource_label(label).unwrap_or(Self::UTF8)
    }

    /// Preserve the difference between an explicit label and the fallback.
    pub fn resource_label(label: &str) -> Option<Self> {
        let label = label.trim().trim_matches(['"', '\'']);
        // Also accept the historical spelling used by TextCodecLatin1.
        if label.eq_ignore_ascii_case("latin-1") {
            return Some(Self::WINDOWS1252);
        }
        Self::for_label(label.as_bytes())
    }

    pub fn name(self) -> &'static str {
        self.0.name()
    }

    pub fn is_unicode(self) -> bool {
        self.0 == UTF_8 || self.0 == UTF_16LE || self.0 == UTF_16BE
    }

    pub fn output(self) -> Self {
        Self(self.0.output_encoding())
    }

    /// Only the optional legacy form encoder calls this. encoding_rs uses
    /// decimal character references for unrepresentable scalars.
    pub fn encode_legacy(self, text: &str) -> Vec<u8> {
        self.0.encode(text).0.into_owned()
    }

    /// No BOM processing here. Network filenames use the exact supplied
    /// charset, with strict or replacement conversion selected by the caller.
    pub fn decode(self, bytes: &[u8], fatal: bool) -> Option<String> {
        if self == Self::UTF8 {
            return if fatal {
                std::str::from_utf8(bytes).ok().map(str::to_owned)
            } else {
                Some(String::from_utf8_lossy(bytes).into_owned())
            };
        }
        Decoder::new(self, fatal)?.decode(bytes, true)
    }

    /// FileReader accepts the replacement encoding, which the public
    /// TextDecoder constructor must reject. A BOM takes precedence over both
    /// the supplied label and the default encoding.
    pub fn decode_file(bytes: &[u8], label: &str) -> String {
        if bytes.is_empty() {
            return String::new();
        }
        let (encoding, skip) = Self::sniff(bytes).unwrap_or_else(|| {
            (
                Self(Encoding::for_label(label.trim().as_bytes()).unwrap_or(UTF_8)),
                0,
            )
        });
        if encoding.0 == encoding_rs::REPLACEMENT {
            return String::from('\u{fffd}');
        }
        let body = &bytes[skip..];
        encoding
            .decode(body, false)
            .unwrap_or_else(|| String::from_utf8_lossy(body).into_owned())
    }

    pub fn sniff(bytes: &[u8]) -> Option<(Self, usize)> {
        Encoding::for_bom(bytes).map(|(encoding, len)| (Self(encoding), len))
    }
}

/// A fresh codec per stream. The caller handles BOM policy (TextDecoder,
/// FileReader and network filenames all have different rules).
pub trait TextCodec {
    fn decode(&mut self, input: &[u8], last: bool) -> Option<String>;
}

pub trait TextCodecProvider {
    fn open(&self, encoding: TextEncoding, fatal: bool) -> Option<Box<dyn TextCodec>>;
}

#[cfg(not(target_os = "wasi"))]
mod native;
#[cfg(not(target_os = "wasi"))]
use native::NativeTextCodecProvider as DefaultProvider;

#[cfg(target_os = "wasi")]
mod host;
#[cfg(target_os = "wasi")]
use host::HostTextCodecProvider as DefaultProvider;

pub struct Decoder(Box<dyn TextCodec>);

impl Decoder {
    pub fn new(encoding: TextEncoding, fatal: bool) -> Option<Self> {
        Self::with_provider(encoding, fatal, &DefaultProvider)
    }

    pub fn with_provider(
        encoding: TextEncoding,
        fatal: bool,
        provider: &dyn TextCodecProvider,
    ) -> Option<Self> {
        // TextCodecUTF8 stays local, especially for incremental HTML input.
        if encoding == TextEncoding::UTF8 {
            return Some(Self(Box::new(Utf8 {
                pending: Vec::new(),
                fatal,
            })));
        }
        provider.open(encoding, fatal).map(Self)
    }

    pub fn decode(&mut self, input: &[u8], last: bool) -> Option<String> {
        self.0.decode(input, last)
    }
}

struct Utf8 {
    pending: Vec<u8>,
    fatal: bool,
}

impl TextCodec for Utf8 {
    fn decode(&mut self, input: &[u8], last: bool) -> Option<String> {
        // Borrow complete chunks. Join only when the previous chunk ended
        // part-way through a scalar, retaining at most three trailing bytes.
        let mut joined;
        let mut rest = if self.pending.is_empty() {
            input
        } else {
            joined = std::mem::take(&mut self.pending);
            joined.extend_from_slice(input);
            &joined
        };
        let mut text = String::with_capacity(rest.len());
        loop {
            match std::str::from_utf8(rest) {
                Ok(valid) => {
                    text.push_str(valid);
                    break;
                }
                Err(error) => {
                    let (valid, after) = rest.split_at(error.valid_up_to());
                    text.push_str(std::str::from_utf8(valid).unwrap());
                    match error.error_len() {
                        None if !last => {
                            self.pending.extend_from_slice(after);
                            break;
                        }
                        _ if self.fatal => return None,
                        Some(len) => {
                            text.push('\u{fffd}');
                            rest = &after[len..];
                        }
                        None => {
                            text.push('\u{fffd}');
                            break;
                        }
                    }
                }
            }
        }
        Some(text)
    }
}
