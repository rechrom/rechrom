//! The Body mixin of Request and Response (idl/body.idl) and body
//! extraction. Chromium core/fetch/body.cc:214-457 and request.cc:216-327
//! (ExtractBody), response.cc:138-232.
//!
//! Blink's body is a BodyStreamBuffer over a BytesConsumer (a Blob's, a
//! FormData's EncodedFormData, a string's or an ArrayBuffer's bytes, or the
//! network loader's). Response can also retain a script-provided stream
//! until a reader consumes it. For complete bodies (including the request
//! transport, which delivers the response at once), the buffer is
//! its bytes or its EncodedFormData, read when consumed; reading a
//! FormData's native File elements goes through their admitted readers.
//! A consumed body is "disturbed" (IsStreamDisturbed), which bodyUsed
//! reports; a null body is never used. Once script asked for `body`, the
//! body also has its ReadableStream (`streams::CreateBodyStream`, the
//! BodyStreamBuffer's stream): reading it disturbs the body, a reader
//! locks it, and consuming the body locks and disturbs it
//! (BodyStreamBuffer::CloseAndLockAndDisturb).

use crate::blob::{self, Blob, RejectPromise};
use crate::dom_url::URLSearchParams;
use crate::promise::{Completed, Rejected, ResolveBytes, Resolved, ScriptJSON, UTF8Decode};
use crate::streams::ReadableStream;
use crate::wrapper_store::{FetchBindingsHost, NativeFromValue};
use interaction::fileapi::{
    EncodedFormData, EncodedFormDataElement, FormDataObject, GenerateUniqueBoundaryString,
};
use interaction::script::ScriptInvocation;
use javascript::javascript_runtime::{
    HostValue, JavaScriptExceptionKind, JavaScriptHostRuntime,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};
use webapi_bindings::idl::{IDLException, IDLResult};

/// Runs a callback in the Window's ScriptState invocation over the call's
/// runtime (the facade's `WithScriptInvocation`): the stream algorithms a
/// body member performs (locking and disturbing the body's stream).
pub type ScriptStateScope<'a> =
    &'a dyn Fn(&mut dyn JavaScriptHostRuntime, &mut dyn FnMut(&dyn ScriptInvocation));

/// A body's source: bytes (a string, a buffer source, a Blob's data, a
/// network response), or a FormData's encoded multipart data, whose File
/// elements are read when the body is.
#[derive(Clone)]
pub enum BodyData {
    Bytes(Arc<[u8]>),
    Form(Arc<EncodedFormData>),
}

impl BodyData {
    /// All bytes of the body (FetchDataLoader::CreateLoaderAsArrayBuffer
    /// draining the BytesConsumer).
    pub fn ReadSync(&self) -> IDLResult<Arc<[u8]>> {
        match self {
            Self::Bytes(bytes) => Ok(bytes.clone()),
            Self::Form(form) => {
                if let Some(bytes) = form.FlattenDataOnly() {
                    return Ok(bytes);
                }
                let mut bytes = Vec::new();
                for element in form.Elements() {
                    match element {
                        EncodedFormDataElement::Data(data) => bytes.extend_from_slice(data),
                        EncodedFormDataElement::File(file) => bytes.extend_from_slice(
                            &file.ReadBytesSync().map_err(|error| {
                                IDLException::TypeError(format!("Failed to read the body: {error}"))
                            })?,
                        ),
                    }
                }
                Ok(Arc::from(bytes))
            }
        }
    }
}

/// The result of extracting a body (fetch spec "extract a body").
pub struct ExtractedBody {
    pub data: BodyData,
    /// The Content-Type the body implies, when it implies one.
    pub content_type: Option<String>,
}

/// ExtractBody (request.cc:216-327; response.cc:138-232 is the same
/// sequence) over the converted BodyInit union: a Blob, a buffer source
/// (crossed as copied bytes), a FormData, a URLSearchParams or a
/// USVString. `random_bytes` fills a multipart boundary's random bytes
/// (FormDataEncoder::GenerateUniqueBoundaryString).
pub fn ExtractBody(
    store: &dyn FetchBindingsHost,
    random_bytes: &dyn Fn(&mut [u8]),
    body: &HostValue,
) -> IDLResult<ExtractedBody> {
    let text = |text: String| ExtractedBody {
        data: BodyData::Bytes(Arc::from(text.into_bytes())),
        content_type: Some("text/plain;charset=UTF-8".into()),
    };
    match body {
        HostValue::Bytes(bytes) => Ok(ExtractedBody {
            data: BodyData::Bytes(bytes.clone()),
            content_type: None,
        }),
        HostValue::String(value) => Ok(text(value.clone())),
        HostValue::String16(units) => Ok(text(String::from_utf16_lossy(units))),
        value => {
            if let Some(blob) = blob::FromValue(store, value) {
                // A Blob's type is its Content-Type when it is not empty.
                let content_type = Some(blob.Type().to_owned()).filter(|t| !t.is_empty());
                return Ok(ExtractedBody {
                    data: BodyData::Bytes(blob.Bytes()?),
                    content_type,
                });
            }
            if let Some(form) = NativeFromValue::<FormDataObject>(store, value) {
                // FormData::EncodeMultiPartFormData and EncodedFormData::
                // FormatContentTypeWithBoundary.
                let mut random = [0u8; 16];
                random_bytes(&mut random);
                let boundary = GenerateUniqueBoundaryString(random);
                let encoded = form.Read(|data| data.EncodeMultiPartFormData(&boundary));
                return Ok(ExtractedBody {
                    data: BodyData::Form(encoded),
                    content_type: Some(format!("multipart/form-data; boundary={boundary}")),
                });
            }
            if let Some(params) = NativeFromValue::<URLSearchParams>(store, value) {
                return Ok(ExtractedBody {
                    data: BodyData::Bytes(Arc::from(params.ToEncodedFormData())),
                    content_type: Some("application/x-www-form-urlencoded;charset=UTF-8".into()),
                });
            }
            Err(IDLException::TypeError(
                "The provided value is not of type '(Blob or BufferSource or FormData or URLSearchParams or USVString)'."
                    .into(),
            ))
        }
    }
}

/// Body (body.h): the buffer, its disturbed flag and, once created, the
/// BodyStreamBuffer's ReadableStream.
pub struct Body {
    buffer: RefCell<Option<BodyData>>,
    disturbed: Cell<bool>,
    stream: RefCell<Option<Rc<ReadableStream>>>,
}

impl Body {
    pub fn new(buffer: Option<BodyData>) -> Self {
        Self {
            buffer: RefCell::new(buffer),
            disturbed: Cell::new(false),
            stream: RefCell::new(None),
        }
    }
    /// BodyStreamBuffer constructed from a ReadableStream
    /// (core/fetch/response.cc:215-221). Do not acquire a reader here.
    pub(crate) fn FromStream(stream: Rc<ReadableStream>) -> Self {
        let body = Self::new(None);
        body.SetStream(stream);
        body
    }

    pub(crate) fn HasBody(&self) -> bool {
        self.buffer.borrow().is_some() || self.stream.borrow().is_some()
    }

    /// A completed body can materialize a stream for the body getter, but
    /// only a body created from a stream has no underlying byte buffer.
    pub(crate) fn StreamSource(&self) -> Option<Rc<ReadableStream>> {
        if self.buffer.borrow().is_some() {
            return None;
        }
        self.Stream()
    }

    /// The body's completed source, if any.
    pub fn Buffer(&self) -> Option<BodyData> {
        self.buffer.borrow().clone()
    }
    /// The body's ReadableStream, once `body` created it
    /// (BodyStreamBuffer::Stream).
    pub fn Stream(&self) -> Option<Rc<ReadableStream>> {
        self.stream.borrow().clone()
    }
    /// Keep `stream` as the body's ReadableStream (the first `body` read).
    pub fn SetStream(&self, stream: Rc<ReadableStream>) {
        *self.stream.borrow_mut() = Some(stream);
    }
    /// Body::IsBodyUsed (body.cc:435-438): a non-null body whose stream is
    /// disturbed (BodyStreamBuffer::IsStreamDisturbed).
    pub fn IsBodyUsed(&self) -> bool {
        self.HasBody()
            && (self.disturbed.get() || self.Stream().is_some_and(|stream| stream.IsDisturbed()))
    }
    /// Body::IsBodyLocked (body.cc:440-443): a non-null body whose stream
    /// has a reader (BodyStreamBuffer::IsStreamLocked).
    pub fn IsBodyLocked(&self) -> bool {
        self.Stream().is_some_and(|stream| stream.IsLocked())
    }
    /// Disturb the body without reading it: the input Request's body once
    /// a new Request took it (request.cc "dummy stream", CloseAndLockAndDisturb).
    pub fn Disturb(&self) {
        self.disturbed.set(true);
    }
    /// Body::RejectInvalidConsumption (core/fetch/body.cc:447-456).
    pub(crate) fn RejectInvalidConsumption(&self) -> IDLResult<()> {
        if self.IsBodyLocked() {
            return Err(IDLException::TypeError("body stream is locked".into()));
        }
        if self.IsBodyUsed() {
            return Err(IDLException::TypeError("body stream already read".into()));
        }
        Ok(())
    }
    /// LoadAndConvertBody for completed bodies: the body's bytes (`None`
    /// for a null body), after which the body is disturbed.
    /// Lock the exposed stream when the loader takes the bytes, as in
    /// BodyStreamBuffer::CloseAndLockAndDisturb (body_stream_buffer.cc:428-439).
    pub fn Consume(
        &self,
        lock_and_disturb: &mut dyn FnMut(&Rc<ReadableStream>),
    ) -> IDLResult<Option<Arc<[u8]>>> {
        self.RejectInvalidConsumption()?;
        let Some(buffer) = self.Buffer() else {
            return Ok(None);
        };
        self.disturbed.set(true);
        if let Some(stream) = self.Stream() {
            lock_and_disturb(&stream);
        }
        buffer.ReadSync().map(Some)
    }
}

/// The Body mixin members of one Request or Response, in the call's realm.
pub struct BodyConsumer<'a> {
    pub store: &'a dyn FetchBindingsHost,
    pub runtime: &'a mut dyn JavaScriptHostRuntime,
    pub json: &'a dyn ScriptJSON,
    pub exception: &'a dyn Fn(&str, &str) -> HostValue,
    /// The Window's ScriptState invocation (the body stream's algorithms).
    pub script: ScriptStateScope<'a>,
}

impl BodyConsumer<'_> {
    fn Reject(&mut self, error: IDLException) -> IDLResult<HostValue> {
        RejectPromise(self.runtime, self.exception, error)
    }
    /// Body::Consume with the stream locked and disturbed in the Window's
    /// ScriptState (ReadableStream::LockAndDisturb).
    fn Consume(&mut self, body: &Body) -> IDLResult<Option<Arc<[u8]>>> {
        let script = self.script;
        let runtime = &mut *self.runtime;
        body.Consume(&mut |stream| {
            script(&mut *runtime, &mut |i| {
                crate::streams::LockAndDisturb(i, stream);
                i.TraceNativeObject(stream.clone());
            })
        })
    }
    /// Body::arrayBuffer (body.cc:264-274): a new ArrayBuffer of the
    /// bytes; an empty one for a null body.
    pub fn ArrayBuffer(&mut self, body: &Body) -> IDLResult<HostValue> {
        match self.Consume(body) {
            Ok(bytes) => Resolved(self.runtime, HostValue::Bytes(bytes.unwrap_or_else(|| Arc::from([])))),
            Err(error) => self.Reject(error),
        }
    }
    /// Body::bytes (core/fetch/body.cc:294-305) uses the same loader and
    /// consumption checks as arrayBuffer. A null body stays undisturbed.
    pub fn Bytes(&mut self, body: &Body) -> IDLResult<HostValue> {
        match self.Consume(body) {
            Ok(bytes) => ResolveBytes(self.runtime, bytes.as_deref().unwrap_or_default()),
            Err(error) => self.Reject(error),
        }
    }
    /// Body::blob (body.cc:276-292): a Blob of the bytes whose type is the
    /// MIME type (`mime_type`, extracted from the header list).
    pub fn Blob(&mut self, body: &Body, mime_type: &str) -> IDLResult<HostValue> {
        match self.Consume(body) {
            Ok(bytes) => {
                let blob = Blob::FromBytes(
                    bytes.unwrap_or_else(|| Arc::from([])),
                    Blob::NormalizeType(mime_type),
                );
                let object = blob::Wrap(self.store, blob);
                let value = self.store.NativeValue(object.id);
                Resolved(self.runtime, value)
            }
            Err(error) => self.Reject(error),
        }
    }
    /// Body::text (body.cc:367-375): the UTF-8 decoded bytes; the empty
    /// string for a null body.
    pub fn Text(&mut self, body: &Body) -> IDLResult<HostValue> {
        match self.Consume(body) {
            Ok(bytes) => {
                let text = bytes.map(|bytes| UTF8Decode(&bytes)).unwrap_or_default();
                Resolved(self.runtime, HostValue::String(text))
            }
            Err(error) => self.Reject(error),
        }
    }
    /// Body::json (body.cc:356-365, BodyJsonConsumer): the decoded text
    /// parsed as JSON; a null body rejects with a SyntaxError.
    pub fn Json(&mut self, body: &Body) -> IDLResult<HostValue> {
        match self.Consume(body) {
            Ok(Some(bytes)) => {
                let parsed = self.json.ParseJSON(self.runtime, &UTF8Decode(&bytes));
                match Completed(parsed) {
                    Ok(value) => Resolved(self.runtime, value),
                    Err(error) => self.Reject(error),
                }
            }
            Ok(None) => Rejected(
                self.runtime,
                JavaScriptExceptionKind::kSyntaxError,
                "Unexpected end of input",
            ),
            Err(error) => self.Reject(error),
        }
    }
}
