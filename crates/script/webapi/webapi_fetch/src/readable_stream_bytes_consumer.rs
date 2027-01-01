//! Response bodies constructed from a ReadableStream. Blink's
//! ReadableStreamBytesConsumer (core/fetch/readable_stream_bytes_consumer.cc)
//! and the byte-collecting FetchDataLoader (fetch_data_loader.cc:139-192).
//! The window already owns a native ReadableStream and a ScriptInvocation.
//! A read request consumes a whole chunk, so no partial span survives EndRead.

use crate::blob::Blob;
use crate::promise::UTF8Decode;
use crate::script_value::value;
use crate::streams::array_buffer::ArrayBuffers;
use crate::streams::{
    AcquireDefaultReader, ReadRequest, ReadableStream, ReadableStreamDefaultReader,
};
use interaction::script::{
    NativeMicrotask, ScriptInvocation, ScriptNativeObject, ScriptPromise, ScriptPromiseCapability,
    Value,
};
use javascript::javascript_runtime::HostValue;
use std::{
    any::Any,
    cell::{Cell, RefCell},
    rc::Rc,
};

/// core/fetch/body.cc:132-150,186-208,264-306,356-375.
pub(crate) enum Conversion {
    ArrayBuffer,
    Bytes,
    Blob(String),
    Json(Option<Value>),
    Text,
}

struct ReadableStreamBytesConsumer {
    stream: Rc<ReadableStream>,
    reader: Rc<ReadableStreamDefaultReader>,
    buffers: ArrayBuffers,
    resolver: ScriptPromiseCapability,
    conversion: Conversion,
    bytes: RefCell<Vec<u8>>,
    inside_read: Cell<bool>,
    // The microtask captures the consumer. Keep its pending buffer on
    // that same traced owner until OnRead runs (readable_stream_bytes_consumer.cc:178-198).
    pending: RefCell<Option<ReadResult>>,
}

impl ScriptNativeObject for ReadableStreamBytesConsumer {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "ReadableStreamBytesConsumer"
    }
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        visit(self.resolver.promise.0.clone());
        visit(self.resolver.resolve.clone());
        visit(self.resolver.reject.clone());
        self.buffers.VisitScriptValues(visit);
        if let Some(ReadResult::Chunk(chunk)) = &*self.pending.borrow() {
            visit(chunk.clone());
        }
        if let Conversion::Json(Some(parse)) = &self.conversion {
            visit(parse.clone());
        }
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        visit(self.stream.clone());
        visit(self.reader.clone());
    }
}

/// BodyStreamBuffer::ReleaseHandle (body_stream_buffer.cc:661-694).
/// Acquire the reader only on consumption, so the body getter still returns
/// the source stream itself, and Read marks that stream disturbed immediately.
pub(crate) fn StartLoading(
    i: &dyn ScriptInvocation,
    stream: Rc<ReadableStream>,
    buffers: ArrayBuffers,
    conversion: Conversion,
) -> Result<ScriptPromise, Value> {
    let resolver = i.NewPromiseCapability()?;
    let promise = resolver.promise.clone();
    let reader = AcquireDefaultReader(i, &stream)?;
    let consumer = Rc::new(ReadableStreamBytesConsumer {
        stream,
        reader,
        buffers,
        resolver,
        conversion,
        bytes: RefCell::new(Vec::new()),
        inside_read: Cell::new(false),
        pending: RefCell::new(None),
    });
    consumer.BeginRead(i);
    Ok(promise)
}

impl ReadableStreamBytesConsumer {
    fn BeginRead(self: &Rc<Self>, i: &dyn ScriptInvocation) {
        self.inside_read.set(true);
        ReadableStreamDefaultReader::Read(i, &self.reader, Rc::new(BytesReadRequest(self.clone())));
        self.inside_read.set(false);
        i.TraceNativeObject(self.stream.clone());
    }

    // ReadableStreamBytesConsumer::OnRead, OnReadDone and OnRejected
    // (readable_stream_bytes_consumer.cc:178-240). Defer a synchronous
    // callback to avoid re-entering Read while draining queued chunks.
    fn Notify(self: &Rc<Self>, i: &dyn ScriptInvocation, result: ReadResult) {
        if self.inside_read.get() {
            *self.pending.borrow_mut() = Some(result);
            let task = Rc::new(ReadCallback(self.clone()));
            if let Err(e) = i.EnqueueMicrotask(task) {
                self.pending.take();
                self.Settle(i, Err(e));
            }
        } else {
            self.OnStateChange(i, &result);
        }
    }

    fn OnStateChange(self: &Rc<Self>, i: &dyn ScriptInvocation, result: &ReadResult) {
        match result {
            ReadResult::Chunk(chunk) => {
                // BytesConsumerReadRequest::ChunkSteps, BeginRead and EndRead
                // (readable_stream_bytes_consumer.cc:32-46,77-132).
                let _keep_alive = i.KeepAlive(std::slice::from_ref(chunk));
                let view = self.buffers.View(i, chunk).ok().flatten();
                if matches!(view, Some(v) if v.constructor == "Uint8Array" && !v.detached) {
                    if let Some(bytes) = i.BufferSourceBytes(chunk) {
                        self.bytes.borrow_mut().extend_from_slice(&bytes);
                        self.BeginRead(i);
                        return;
                    }
                }
            }
            ReadResult::Done => {
                let bytes = self.bytes.take();
                let output = match &self.conversion {
                    Conversion::ArrayBuffer => Ok(value(HostValue::Bytes(bytes.into()))),
                    Conversion::Bytes => i.CreateUint8Array(&bytes),
                    Conversion::Text => Ok(value(HostValue::String(UTF8Decode(&bytes)))),
                    Conversion::Json(Some(parse)) => {
                        let text = value(HostValue::String(UTF8Decode(&bytes)));
                        i.Call(parse, &i.Undefined(), &[text])
                    }
                    Conversion::Json(None) => Err(i.TypeError(
                        &"The realm's JSON parser is unavailable"
                            .encode_utf16()
                            .collect::<Vec<_>>(),
                    )),
                    Conversion::Blob(mime) => Ok(i.NativeObjectValue(Blob::FromBytes(
                        bytes.into(),
                        Blob::NormalizeType(mime),
                    ))),
                };
                self.Settle(i, output);
                return;
            }
            ReadResult::Failed => {}
        }
        // BodyConsumerBase::DidFetchDataLoadFailed (body.cc:52-59).
        self.Settle(
            i,
            Err(i.TypeError(&"Failed to fetch".encode_utf16().collect::<Vec<_>>())),
        );
    }

    fn Settle(&self, i: &dyn ScriptInvocation, result: Result<Value, Value>) {
        if !i.ContextIsValid() {
            return;
        }
        let (handler, arg) = match result {
            Ok(v) => (&self.resolver.resolve, v),
            Err(e) => (&self.resolver.reject, e),
        };
        let _ = i.Call(handler, &i.Undefined(), &[arg]);
    }
}

enum ReadResult {
    Chunk(Value),
    Done,
    Failed,
}

struct BytesReadRequest(Rc<ReadableStreamBytesConsumer>);

impl ReadRequest for BytesReadRequest {
    fn ChunkSteps(&self, i: &dyn ScriptInvocation, chunk: Value) {
        self.0.Notify(i, ReadResult::Chunk(chunk));
    }
    fn CloseSteps(&self, i: &dyn ScriptInvocation) {
        self.0.Notify(i, ReadResult::Done);
    }
    fn ErrorSteps(&self, i: &dyn ScriptInvocation, _e: Value) {
        self.0.Notify(i, ReadResult::Failed);
    }
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        self.0.VisitScriptValues(visit);
    }
}

struct ReadCallback(Rc<ReadableStreamBytesConsumer>);

impl NativeMicrotask for ReadCallback {
    fn Run(&self, i: &dyn ScriptInvocation) {
        if let Some(result) = self.0.pending.take() {
            self.0.OnStateChange(i, &result);
        }
    }
    fn Captures(&self) -> Vec<Rc<dyn ScriptNativeObject>> {
        vec![self.0.clone()]
    }
}
