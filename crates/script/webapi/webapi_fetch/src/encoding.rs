//! Blink modules/encoding TextEncoder and TextDecoder (text_encoder.cc,
//! text_decoder.cc:40-149; text_encoder.idl, text_decoder.idl and their
//! dictionaries) behind the generated `TextEncoderImpl` /
//! `TextDecoderImpl`. Blink's TextCodec registry is the WHATWG Encoding
//! Standard's codec set, which `encoding_rs` implements (labels, names,
//! decoders, the replacement encoding).
//!
//! Both are wrapper objects of the Window's store (`StoreAt`); a
//! TextDecoder keeps its codec between streaming decode() calls
//! (`codec_`, `do_not_flush_`, `bom_seen_`).
//!
//! TextEncoder.encodeInto is a [ViewReference] operation: the caller's
//! Uint8Array crosses as itself and [`EncodeInto`]'s bytes are written
//! into it through the realm runtime (text_encoder.cc EncodeInto: whole
//! code points that fit).

use crate::wrapper_store::FetchBindingsHost;
use encoding_rs::{CoderResult, Decoder, DecoderResult, Encoding, REPLACEMENT, UTF_16BE, UTF_16LE, UTF_8};
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue, JavaScriptHostRuntime};
use std::{any::Any, cell::RefCell, rc::Rc, sync::Arc};
use webapi_bindings::idl::{DOMString, IDLBufferSource, IDLBufferView, IDLException, IDLOperation, IDLResult};

/// A TextEncoder (stateless: always UTF-8).
pub struct TextEncoderOwner;

impl ScriptNativeObject for TextEncoderOwner {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "TextEncoder"
    }
}

/// A TextDecoder (text_decoder.h): its encoding, flags and streaming codec.
pub struct TextDecoderOwner {
    encoding: &'static Encoding,
    fatal: bool,
    ignore_bom: bool,
    state: RefCell<DecoderState>,
}

#[derive(Default)]
struct DecoderState {
    codec: Option<Decoder>,
    do_not_flush: bool,
    bom_seen: bool,
}

impl ScriptNativeObject for TextDecoderOwner {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "TextDecoder"
    }
}

fn IsASCIIWhiteSpace(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0c' | '\r' | ' ')
}

impl TextDecoderOwner {
    /// text_decoder.cc:42-58 TextDecoder::Create: the label without ASCII
    /// whitespace must name an encoding other than replacement.
    pub fn Create(label: &str, fatal: bool, ignore_bom: bool) -> IDLResult<Self> {
        let trimmed = label.trim_matches(IsASCIIWhiteSpace);
        match Encoding::for_label(trimmed.as_bytes()) {
            Some(encoding) if encoding != REPLACEMENT => Ok(Self {
                encoding,
                fatal,
                ignore_bom,
                state: RefCell::default(),
            }),
            _ => Err(IDLException::RangeError(format!(
                "The encoding label provided ('{label}') is invalid."
            ))),
        }
    }
    /// TextDecoder::fatal (text_decoder.h).
    pub fn Fatal(&self) -> bool {
        self.fatal
    }
    /// TextDecoder::ignoreBOM (text_decoder.h).
    pub fn IgnoreBOM(&self) -> bool {
        self.ignore_bom
    }
    /// text_decoder.cc:68-76: the lowercase encoding name.
    pub fn EncodingName(&self) -> String {
        self.encoding.name().to_ascii_lowercase()
    }
    /// text_decoder.cc:78-141 TextDecoder::decode / Decode.
    pub fn Decode(&self, input: &[u8], stream: bool) -> IDLResult<String> {
        if input.len() > u32::MAX as usize {
            return Err(IDLException::RangeError(
                "Buffer size exceeds maximum heap object size.".into(),
            ));
        }
        let mut state = self.state.borrow_mut();
        if !state.do_not_flush {
            if state.codec.is_none() {
                state.codec = Some(self.encoding.new_decoder_without_bom_handling());
            }
            state.bom_seen = false;
        }
        state.do_not_flush = stream;
        let last = !stream;
        let codec = state.codec.as_mut().expect("TextDecoder codec");
        let decoded = DecodeChunk(codec, input, last, self.fatal);
        let mut text = match decoded {
            Some(text) => text,
            None => {
                // If flushing, the error does not persist.
                if !stream {
                    state.codec = None;
                }
                return Err(IDLException::TypeError("The encoded data was not valid.".into()));
            }
        };
        // A flushed codec is reused (`!do_not_flush_` keeps `codec_`), but
        // encoding_rs decoders end at `last`: start a fresh one.
        if last {
            state.codec = None;
        }
        if !self.ignore_bom && !state.bom_seen && !text.is_empty() {
            state.bom_seen = true;
            if text.starts_with('\u{feff}')
                && (self.encoding == UTF_8 || self.encoding == UTF_16LE || self.encoding == UTF_16BE)
            {
                text.drain(..'\u{feff}'.len_utf8());
            }
        }
        Ok(text)
    }
}

/// One codec call, growing the output until the input is consumed. `None`
/// when `fatal` and the input is malformed.
fn DecodeChunk(codec: &mut Decoder, input: &[u8], last: bool, fatal: bool) -> Option<String> {
    let mut out = String::new();
    let mut read = 0;
    loop {
        let needed = if fatal {
            codec.max_utf8_buffer_length_without_replacement(input.len() - read)
        } else {
            codec.max_utf8_buffer_length(input.len() - read)
        }
        .unwrap_or(input.len() - read + 16);
        out.reserve(needed.max(16));
        if fatal {
            let (result, consumed) =
                codec.decode_to_string_without_replacement(&input[read..], &mut out, last);
            read += consumed;
            match result {
                DecoderResult::InputEmpty => return Some(out),
                DecoderResult::Malformed(..) => return None,
                DecoderResult::OutputFull => continue,
            }
        } else {
            let (result, consumed, _) = codec.decode_to_string(&input[read..], &mut out, last);
            read += consumed;
            match result {
                CoderResult::InputEmpty => return Some(out),
                CoderResult::OutputFull => continue,
            }
        }
    }
}

/// TextEncoder::encodeInto's native half: the UTF-8 bytes of the longest
/// prefix of whole code points of `source` that fit in `available` bytes,
/// and that prefix's length in UTF-16 code units (`read`).
pub fn EncodeInto(source: &str, available: usize) -> (u64, Vec<u8>) {
    let mut bytes = Vec::new();
    let mut read = 0u64;
    for c in source.chars() {
        let length = c.len_utf8();
        if bytes.len() + length > available {
            break;
        }
        let mut buffer = [0u8; 4];
        bytes.extend_from_slice(c.encode_utf8(&mut buffer).as_bytes());
        read += c.len_utf16() as u64;
    }
    (read, bytes)
}

/// The receiver of one generated TextEncoder / TextDecoder member: wrapper
/// `receiver` of the Window's store (0 for a constructor).
pub struct EncodingBinding<'a, 'r> {
    pub store: &'a dyn FetchBindingsHost,
    pub receiver: u64,
    /// The realm runtime of the current script invocation (encodeInto
    /// writes into the caller's view).
    pub runtime: Option<&'a mut (dyn JavaScriptHostRuntime + 'r)>,
}

impl EncodingBinding<'_, '_> {
    fn Decoder(&self) -> IDLResult<Rc<TextDecoderOwner>> {
        let object = self
            .store
            .ScriptObject(self.receiver)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))?;
        let any: Rc<dyn Any> = object;
        any.downcast::<TextDecoderOwner>()
            .map_err(|_| IDLException::TypeError("Illegal invocation".into()))
    }
    fn Bind(&self, object: Rc<dyn ScriptNativeObject>) -> HostObjectRef {
        let id = self.store.Allocate();
        self.store.StoreAt(id, object);
        HostObjectRef { id }
    }
}

// cpp: third_party/blink/renderer/modules/encoding/text_encoder.cc
impl crate::idl::TextEncoderImpl for EncodingBinding<'_, '_> {
    fn Constructor(&mut self) -> IDLResult<HostObjectRef> {
        Ok(self.Bind(Rc::new(TextEncoderOwner)))
    }
    fn encoding(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text("utf-8".into()))
    }
    /// TextEncoder::encode: the USVString's UTF-8 bytes.
    fn encode(&mut self, input: DOMString) -> IDLResult<IDLBufferSource> {
        Ok(Arc::from(input.ToText().into_bytes()))
    }
    /// text_encoder.cc:90-103 TextEncoder::encodeInto ([ViewReference]):
    /// TextCodec::EncodeInto writes the UTF-8 bytes of the longest prefix of
    /// whole code points that fits into `destination` in place; `read` is
    /// that prefix's length in UTF-16 code units, `written` its bytes.
    fn encodeInto(
        &mut self,
        source: DOMString,
        destination: IDLBufferView,
    ) -> IDLResult<crate::idl::TextEncoderEncodeIntoResult> {
        let Some(runtime) = self.runtime.as_deref_mut() else {
            return Err(IDLException::TypeError("encodeInto requires a script invocation".into()));
        };
        // A detached destination has no bytes to write.
        let available = runtime
            .TypedArrayInfo(&destination.0)
            .map_or(0, |(_, length)| length);
        let (read, bytes) = EncodeInto(&source.ToText(), available);
        if !bytes.is_empty() && !runtime.WriteTypedArray(&destination.0, &bytes) {
            return Err(IDLException::TypeError("The destination is detached.".into()));
        }
        Ok(crate::idl::TextEncoderEncodeIntoResult {
            read: Some(read),
            written: Some(bytes.len() as u64),
        })
    }
}

// cpp: third_party/blink/renderer/modules/encoding/text_decoder.cc
impl crate::idl::TextDecoderImpl for EncodingBinding<'_, '_> {
    fn Constructor(
        &mut self,
        label: DOMString,
        options: crate::idl::TextDecoderOptions,
    ) -> IDLResult<HostObjectRef> {
        let decoder = TextDecoderOwner::Create(&label.ToText(), options.fatal, options.ignoreBOM)?;
        Ok(self.Bind(Rc::new(decoder)))
    }
    fn encoding(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Decoder()?.EncodingName()))
    }
    fn fatal(&self) -> IDLResult<bool> {
        Ok(self.Decoder()?.fatal)
    }
    fn ignoreBOM(&self) -> IDLResult<bool> {
        Ok(self.Decoder()?.ignore_bom)
    }
    fn decode(
        &mut self,
        input: Option<IDLBufferSource>,
        options: crate::idl::TextDecodeOptions,
    ) -> IDLResult<DOMString> {
        let decoder = self.Decoder()?;
        let bytes: &[u8] = input.as_deref().unwrap_or(&[]);
        decoder.Decode(bytes, options.stream).map(DOMString::Text)
    }
}

/// Whether `interface` is TextEncoder or TextDecoder.
pub fn IsEncoding(interface: &str) -> bool {
    matches!(interface, "TextEncoder" | "TextDecoder")
}

/// Dispatch one generated TextEncoder / TextDecoder member on wrapper
/// `receiver` (0 for a constructor). `None` when the interface binds no
/// such member for `operation`.
pub fn DispatchEncoding(
    store: &dyn FetchBindingsHost,
    interface: &str,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
    runtime: Option<&mut dyn JavaScriptHostRuntime>,
) -> Option<HostResult> {
    let mut binding = EncodingBinding {
        store,
        receiver,
        runtime,
    };
    match interface {
        "TextEncoder" => crate::idl::DispatchTextEncoder(&mut binding, operation, member, arguments),
        "TextDecoder" => crate::idl::DispatchTextDecoder(&mut binding, operation, member, arguments),
        _ => None,
    }
}
