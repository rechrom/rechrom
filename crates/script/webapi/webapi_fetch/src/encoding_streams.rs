//! Blink modules/encoding TextEncoderStream (text_encoder_stream.cc) and
//! TextDecoderStream (text_decoder_stream.cc with core/streams/
//! text_decoder_transformer.cc) at 6c1d401f: TransformStreams over a native
//! TransformStreamTransformer, the decoder over this area's
//! `encoding::TextDecoderOwner` codec.

use crate::encoding::TextDecoderOwner;
use crate::streams::{TransformStream, TransformStreamDefaultController, TransformStreamTransformer};
use interaction::script::{ScriptInvocation, ScriptNativeObject, Value};
use std::{any::Any, cell::Cell, rc::Rc};
use webapi_bindings::idl::{IDLException, IDLExceptionData};

fn Units(message: &str) -> Vec<u16> {
    message.encode_utf16().collect()
}

/// The exception of an IDLException raised by a native step.
pub(crate) fn ExceptionValue(i: &dyn ScriptInvocation, exception: IDLException) -> Value {
    match exception.Data() {
        Some(IDLExceptionData::RangeError(message)) => i.RangeError(&Units(message)),
        Some(IDLExceptionData::TypeError(message)) => i.TypeError(&Units(message)),
        Some(IDLExceptionData::DOMException { name, message }) => {
            let name: &'static str = match name.as_str() {
                "InvalidStateError" => "InvalidStateError",
                "NotSupportedError" => "NotSupportedError",
                _ => "OperationError",
            };
            i.DOMException(name, message)
        }
        None | Some(IDLExceptionData::Script(_)) => i.TypeError(&Units("The operation failed.")),
    }
}

/// U+FFFD in UTF-8 (ReplacementCharacterInUtf8).
const REPLACEMENT_CHARACTER_IN_UTF8: &[u8] = "\u{fffd}".as_bytes();

fn IsHighSurrogate(unit: u16) -> bool {
    (0xD800..=0xDBFF).contains(&unit)
}

fn IsLowSurrogate(unit: u16) -> bool {
    (0xDC00..=0xDFFF).contains(&unit)
}

/// The UTF-8 encoding of `units`; an unpaired surrogate becomes U+FFFD (the
/// UTF-8 TextCodec's handling of unencodable code units).
fn EncodeUtf8(units: &[u16]) -> Vec<u8> {
    String::from_utf16_lossy(units).into_bytes()
}

/// TextEncoderStream::Transformer (text_encoder_stream.cc:27-160).
struct TextEncoderTransformer {
    pending_high_surrogate: Cell<Option<u16>>,
}

impl TextEncoderTransformer {
    /// Encode16BitString: the prefix (a completed astral character or a
    /// replacement character) and the encoded rest, `None` when there is no
    /// output.
    fn Encode16BitString(&self, input: &[u16], high_surrogate: Option<u16>) -> Option<Vec<u8>> {
        let mut prefix = Vec::new();
        let mut span = input;
        if let Some(high_surrogate) = high_surrogate {
            let code_unit = span[0];
            if IsLowSurrogate(code_unit) {
                prefix = EncodeUtf8(&[high_surrogate, code_unit]);
                span = &span[1..];
                if span.is_empty() {
                    return Some(prefix);
                }
            } else {
                prefix = REPLACEMENT_CHARACTER_IN_UTF8.to_vec();
            }
        }
        let final_token = *span.last().expect("non-empty input");
        if IsHighSurrogate(final_token) {
            self.pending_high_surrogate.set(Some(final_token));
            span = &span[..span.len() - 1];
            if span.is_empty() {
                return (!prefix.is_empty()).then_some(prefix);
            }
        }
        prefix.extend(EncodeUtf8(span));
        Some(prefix)
    }
}

impl TransformStreamTransformer for TextEncoderTransformer {
    /// The "encode and enqueue a chunk" algorithm.
    fn Transform(
        &self,
        i: &dyn ScriptInvocation,
        chunk: Value,
        controller: &Rc<TransformStreamDefaultController>,
    ) -> Result<(), Value> {
        let input = i.ToString(&chunk)?;
        if input.is_empty() {
            return Ok(());
        }
        let high_surrogate = self.pending_high_surrogate.take();
        let Some(bytes) = self.Encode16BitString(&input, high_surrogate) else {
            return Ok(());
        };
        let array = i.CreateUint8Array(&bytes)?;
        TransformStreamDefaultController::Enqueue(i, controller, array)
    }
    /// The "encode and flush" algorithm.
    fn Flush(&self, i: &dyn ScriptInvocation, controller: &Rc<TransformStreamDefaultController>) -> Result<(), Value> {
        if self.pending_high_surrogate.take().is_none() {
            return Ok(());
        }
        let array = i.CreateUint8Array(REPLACEMENT_CHARACTER_IN_UTF8)?;
        TransformStreamDefaultController::Enqueue(i, controller, array)
    }
}

/// TextEncoderStream (text_encoder_stream.h).
pub struct TextEncoderStream {
    transform: Rc<TransformStream>,
}

impl ScriptNativeObject for TextEncoderStream {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "TextEncoderStream"
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        visit(self.transform.clone());
    }
}

impl TextEncoderStream {
    /// TextEncoderStream::Create (text_encoder_stream.cc:162-166).
    pub fn Create(
        i: &dyn ScriptInvocation,
        abort: Rc<interaction::abort::AbortController>,
    ) -> Result<Rc<Self>, Value> {
        let transformer = Rc::new(TextEncoderTransformer {
            pending_high_surrogate: Cell::new(None),
        });
        let transform = crate::streams::CreateTransformStreamWithTransformer(i, transformer, abort)?;
        Ok(Rc::new(Self { transform }))
    }
    pub fn Transform(&self) -> &Rc<TransformStream> {
        &self.transform
    }
}

/// TextDecoderTransformer (core/streams/text_decoder_transformer.cc).
struct TextDecoderTransformer {
    decoder: Rc<TextDecoderOwner>,
}

impl TextDecoderTransformer {
    fn Enqueue(
        i: &dyn ScriptInvocation,
        controller: &Rc<TransformStreamDefaultController>,
        text: String,
    ) -> Result<(), Value> {
        if text.is_empty() {
            return Ok(());
        }
        TransformStreamDefaultController::Enqueue(i, controller, i.String(&Units(&text)))
    }
}

impl TransformStreamTransformer for TextDecoderTransformer {
    /// The "decode and enqueue a chunk" algorithm.
    fn Transform(
        &self,
        i: &dyn ScriptInvocation,
        chunk: Value,
        controller: &Rc<TransformStreamDefaultController>,
    ) -> Result<(), Value> {
        let Some(bytes) = i.BufferSourceBytes(&chunk) else {
            return Err(i.TypeError(&Units(
                "The provided value is not of type '(ArrayBuffer or ArrayBufferView)'.",
            )));
        };
        let text = self.decoder.Decode(&bytes, true).map_err(|e| ExceptionValue(i, e))?;
        Self::Enqueue(i, controller, text)
    }
    /// The "flush and enqueue" algorithm.
    fn Flush(&self, i: &dyn ScriptInvocation, controller: &Rc<TransformStreamDefaultController>) -> Result<(), Value> {
        let text = self.decoder.Decode(&[], false).map_err(|e| ExceptionValue(i, e))?;
        Self::Enqueue(i, controller, text)
    }
}

/// TextDecoderStream (text_decoder_stream.h).
pub struct TextDecoderStream {
    transform: Rc<TransformStream>,
    decoder: Rc<TextDecoderOwner>,
}

impl ScriptNativeObject for TextDecoderStream {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "TextDecoderStream"
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        visit(self.transform.clone());
    }
}

impl TextDecoderStream {
    /// TextDecoderStream::Create (text_decoder_stream.cc:24-40): the label
    /// must name an encoding other than replacement (a RangeError).
    pub fn Create(
        i: &dyn ScriptInvocation,
        label: &str,
        fatal: bool,
        ignore_bom: bool,
        abort: Rc<interaction::abort::AbortController>,
    ) -> Result<Rc<Self>, Value> {
        let decoder = Rc::new(TextDecoderOwner::Create(label, fatal, ignore_bom).map_err(|e| ExceptionValue(i, e))?);
        let transformer = Rc::new(TextDecoderTransformer {
            decoder: decoder.clone(),
        });
        let transform = crate::streams::CreateTransformStreamWithTransformer(i, transformer, abort)?;
        Ok(Rc::new(Self { transform, decoder }))
    }
    pub fn Transform(&self) -> &Rc<TransformStream> {
        &self.transform
    }
    /// TextDecoderStream::encoding (text_decoder_stream.cc:44-46).
    pub fn Encoding(&self) -> String {
        self.decoder.EncodingName()
    }
    pub fn Fatal(&self) -> bool {
        self.decoder.Fatal()
    }
    pub fn IgnoreBOM(&self) -> bool {
        self.decoder.IgnoreBOM()
    }
}
