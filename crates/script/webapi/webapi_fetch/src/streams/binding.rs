//! The generated ReadableStream, ReadableStreamDefaultController and
//! ReadableStreamDefaultReader members (idl/readable_stream*.idl) over the
//! natives of this module, in the Window's ScriptState invocation
//! ([CallWith=ScriptState]).

use super::array_buffer::ArrayBuffers;
use super::readable_byte_stream_controller::ReadableByteStreamController;
use super::pipe_to_engine::{PipeOptions, PipeToEngine};
use super::readable_stream::{self, ReadableStream};
use super::readable_stream_byob_reader::ReadableStreamBYOBReader;
use super::readable_stream_byob_request::ReadableStreamBYOBRequest;
use super::readable_stream_default_controller::ReadableStreamDefaultController;
use super::readable_stream_default_reader::ReadableStreamDefaultReader;
use super::transform_stream::{self, TransformStream, TransformStreamDefaultController};
use super::writable_stream::{self, WritableStream};
use super::writable_stream_default_controller::WritableStreamDefaultController;
use super::writable_stream_default_writer::WritableStreamDefaultWriter;
use crate::compression_streams::CompressionStream;
use crate::encoding_streams::{TextDecoderStream, TextEncoderStream};
use crate::idl::{
    CompressionStreamImpl, DecompressionStreamImpl, ReadableByteStreamControllerImpl,
    ReadableStreamBYOBReaderImpl, ReadableStreamBYOBReaderReadOptions,
    ReadableStreamBYOBRequestImpl, ReadableStreamDefaultControllerImpl,
    ReadableStreamDefaultReaderImpl, ReadableStreamGetReaderOptions, ReadableStreamImpl,
    TextDecoderOptions, TextDecoderStreamImpl, TextEncoderStreamImpl, TransformStreamDefaultControllerImpl,
    TransformStreamImpl, WritableStreamDefaultControllerImpl, WritableStreamDefaultWriterImpl,
    WritableStreamImpl,
};
use interaction::abort::AbortController;
use javascript::javascript_runtime::JavaScriptNull;
use webapi_bindings::idl::{DOMString, IDLBufferView};
use crate::script_value::{host, value};
use crate::wrapper_store::{FetchBindingsHost, NativeFromValue};
use interaction::script::{ScriptInvocation, ScriptNativeObject, ScriptPromise, Value};
use javascript::javascript_runtime::{HostObjectRef, HostValue};
use std::{any::Any, rc::Rc};
use webapi_bindings::idl::{IDLException, IDLResult, ScriptException};

fn Illegal() -> IDLException {
    IDLException::TypeError("Illegal invocation".into())
}

/// An exception the steps threw (ExceptionState rethrowing the value).
fn Thrown(e: Value) -> IDLException {
    IDLException::Script(ScriptException {
        thrown: Some(host(&e)),
        exception: None,
    })
}

/// The realm could not create a promise (its context is going away).
fn NoPromise() -> IDLException {
    IDLException::TypeError("The execution context is not valid".into())
}

fn Promise(promise: Option<ScriptPromise>) -> IDLResult<HostValue> {
    promise.map(|promise| host(&promise.0)).ok_or_else(NoPromise)
}

/// The receiver of one generated streams member: wrapper `receiver` of the
/// Window's store (0 for a constructor) in the current ScriptState
/// invocation.
pub struct StreamsBinding<'a> {
    pub store: &'a dyn FetchBindingsHost,
    pub invocation: &'a dyn ScriptInvocation,
    pub receiver: u64,
    /// The realm's ArrayBuffer steps (`__streamsArrayBuffer`), once the
    /// bootstrap captured them.
    pub array_buffers: Option<ArrayBuffers>,
}

impl StreamsBinding<'_> {
    fn Native<T: Any>(&self) -> IDLResult<Rc<T>> {
        NativeFromValue::<T>(self.store, &HostValue::Object(HostObjectRef { id: self.receiver }))
            .ok_or_else(Illegal)
    }
    /// The wrapper of `native`, with its Trace published.
    fn Wrap(&self, native: Rc<dyn ScriptNativeObject>) -> HostObjectRef {
        let id = self.store.EnsureObject(native.clone());
        self.store.Trace(native);
        HostObjectRef { id }
    }
    /// Publish the Trace of the receiver and of the stream it belongs to
    /// after a member changed them.
    pub fn TraceReceiver(&self) {
        let Some(object) = self.store.ScriptObject(self.receiver) else {
            return;
        };
        let any: Rc<dyn Any> = object.clone();
        let stream: Option<Rc<dyn ScriptNativeObject>> = if let Ok(stream) = any.clone().downcast::<ReadableStream>() {
            Some(stream)
        } else if let Ok(reader) = any.clone().downcast::<ReadableStreamDefaultReader>() {
            reader.Stream().map(|stream| stream as Rc<dyn ScriptNativeObject>)
        } else if let Ok(controller) = any.clone().downcast::<ReadableStreamDefaultController>() {
            controller.Stream().map(|stream| stream as Rc<dyn ScriptNativeObject>)
        } else if let Ok(controller) = any.clone().downcast::<ReadableByteStreamController>() {
            controller.Stream().map(|stream| stream as Rc<dyn ScriptNativeObject>)
        } else if let Ok(reader) = any.clone().downcast::<ReadableStreamBYOBReader>() {
            reader.Stream().map(|stream| stream as Rc<dyn ScriptNativeObject>)
        } else if let Ok(writer) = any.clone().downcast::<WritableStreamDefaultWriter>() {
            writer.OwnerWritableStream().map(|stream| stream as Rc<dyn ScriptNativeObject>)
        } else if let Ok(controller) = any.clone().downcast::<WritableStreamDefaultController>() {
            controller.Stream().map(|stream| stream as Rc<dyn ScriptNativeObject>)
        } else if let Ok(controller) = any.downcast::<TransformStreamDefaultController>() {
            controller.Stream().map(|stream| stream as Rc<dyn ScriptNativeObject>)
        } else {
            None
        };
        self.invocation.TraceNativeObject(object);
        if let Some(stream) = stream {
            self.invocation.TraceNativeObject(stream);
        }
    }

    /// A new AbortController over the Window's store (AbortController::
    /// Create(script_state)), for a WritableStreamDefaultController.
    fn NewAbortController(&self) -> Rc<AbortController> {
        let store = self.store;
        let signal_id = store.Allocate();
        let controller = AbortController::new(store.AbortSignalContext(signal_id));
        store.StoreAt(signal_id, controller.Signal().clone());
        controller
    }

    /// The native `T` a script value read by GetV wraps.
    fn NativeOf<T: Any>(&self, v: &Value) -> Option<Rc<T>> {
        NativeFromValue::<T>(self.store, &host(v))
    }

    /// StreamPipeOptions conversion (stream_pipe_options.idl, PipeOptions
    /// in pipe_options.cc): its members in lexicographic order.
    fn PipeOptions(&self, member: &str, options: Option<HostValue>) -> IDLResult<PipeOptions> {
        let i = self.invocation;
        let options = value(options.unwrap_or_default());
        if i.IsUndefined(&options) || i.IsNull(&options) {
            return Ok(PipeOptions::default());
        }
        if !i.IsObject(&options) {
            return Err(IDLException::TypeError(format!(
                "Failed to execute '{member}' on 'ReadableStream': The provided value is not of type 'StreamPipeOptions'."
            )));
        }
        let prevent_abort = i.Get(&options, "preventAbort").map_err(Thrown)?;
        let prevent_cancel = i.Get(&options, "preventCancel").map_err(Thrown)?;
        let prevent_close = i.Get(&options, "preventClose").map_err(Thrown)?;
        let signal = i.Get(&options, "signal").map_err(Thrown)?;
        let signal = if i.IsUndefined(&signal) {
            None
        } else {
            Some(self.store.SignalFromValue(&host(&signal)).ok_or_else(|| {
                IDLException::TypeError(format!(
                    "Failed to execute '{member}' on 'ReadableStream': Failed to read the 'signal' property from 'StreamPipeOptions': Failed to convert value to 'AbortSignal'."
                ))
            })?)
        };
        Ok(PipeOptions {
            prevent_close: i.ToBoolean(&prevent_close),
            prevent_abort: i.ToBoolean(&prevent_abort),
            prevent_cancel: i.ToBoolean(&prevent_cancel),
            signal,
        })
    }
}

// cpp: third_party/blink/renderer/core/streams/readable_stream.cc
impl ReadableStreamImpl for StreamsBinding<'_> {
    /// ReadableStream::Create(script_state, underlying_source, strategy)
    /// (readable_stream.cc:287-299, InitInternal 682-791).
    fn Constructor(
        &mut self,
        underlying_source: Option<HostValue>,
        strategy: Option<HostValue>,
    ) -> IDLResult<HostObjectRef> {
        let i = self.invocation;
        let stream = readable_stream::Create(
            i,
            value(underlying_source.unwrap_or_default()),
            value(strategy.unwrap_or_default()),
            self.array_buffers.clone(),
        )
        .map_err(Thrown)?;
        Ok(self.Wrap(stream))
    }
    /// ReadableStream::locked (readable_stream.cc:487-491).
    fn locked(&self) -> IDLResult<bool> {
        Ok(self.Native::<ReadableStream>()?.IsLocked())
    }
    /// ReadableStream::cancel (readable_stream.cc:503-518).
    fn cancel(&mut self, reason: Option<HostValue>) -> IDLResult<HostValue> {
        let stream = self.Native::<ReadableStream>()?;
        // 2. If ! IsReadableStreamLocked(this) is true, return a promise
        //    rejected with a TypeError exception.
        if stream.IsLocked() {
            return Err(IDLException::TypeError("Cannot cancel a locked stream".into()));
        }
        // 3. Return ! ReadableStreamCancel(this, reason).
        Promise(readable_stream::Cancel(
            self.invocation,
            &stream,
            value(reason.unwrap_or_default()),
        ))
    }
    /// ReadableStream::getReader (readable_stream.cc:520-554).
    fn getReader(
        &mut self,
        options: Option<ReadableStreamGetReaderOptions>,
    ) -> IDLResult<HostObjectRef> {
        let stream = self.Native::<ReadableStream>()?;
        // 1. If options["mode"] does not exist, return ?
        //    AcquireReadableStreamDefaultReader(this).
        if options.and_then(|options| options.mode).is_some() {
            // 2. Assert: options["mode"] is "byob".
            // 3. Return ? AcquireReadableStreamBYOBReader(this).
            let reader = readable_stream::AcquireBYOBReader(self.invocation, &stream).map_err(Thrown)?;
            return Ok(self.Wrap(reader));
        }
        let reader = readable_stream::AcquireDefaultReader(self.invocation, &stream).map_err(Thrown)?;
        Ok(self.Wrap(reader))
    }
    /// ReadableStream::pipeThrough (readable_stream.cc:587-630). The
    /// ReadableWritablePair dictionary is converted here (`transform` binds
    /// as `any`): its members in lexicographic order.
    fn pipeThrough(&mut self, transform: HostValue, options: Option<HostValue>) -> IDLResult<HostObjectRef> {
        let i = self.invocation;
        let stream = self.Native::<ReadableStream>()?;
        let pair = value(transform);
        if !i.IsObject(&pair) {
            return Err(IDLException::TypeError(
                "Failed to execute 'pipeThrough' on 'ReadableStream': parameter 1 is not of type 'ReadableWritablePair'.".into(),
            ));
        }
        let member = |name: &str, interface: &str| {
            IDLException::TypeError(format!(
                "Failed to execute 'pipeThrough' on 'ReadableStream': Failed to read the '{name}' property from 'ReadableWritablePair': Failed to convert value to '{interface}'."
            ))
        };
        let readable_value = i.Get(&pair, "readable").map_err(Thrown)?;
        let readable_stream = self
            .NativeOf::<ReadableStream>(&readable_value)
            .ok_or_else(|| member("readable", "ReadableStream"))?;
        let writable_value = i.Get(&pair, "writable").map_err(Thrown)?;
        let writable_stream = self
            .NativeOf::<WritableStream>(&writable_value)
            .ok_or_else(|| member("writable", "WritableStream"))?;
        // 1. If ! IsReadableStreamLocked(this) is true, throw a TypeError
        //    exception.
        if stream.IsLocked() {
            return Err(IDLException::TypeError("Cannot pipe a locked stream".into()));
        }
        // 2. If ! IsWritableStreamLocked(transform["writable"]) is true, throw
        //    a TypeError exception.
        if writable_stream.IsLocked() {
            return Err(IDLException::TypeError("parameter 1's 'writable' is locked".into()));
        }
        // 3. Let signal be options["signal"] if it exists.
        let pipe_options = self.PipeOptions("pipeThrough", options)?;
        // 4. Let promise be ! ReadableStreamPipeTo(this, transform["writable"],
        //    ...).
        // 5. Set promise.[[PromiseIsHandled]] to true.
        if let Some(promise) = PipeToEngine::Start(i, &stream, &writable_stream, pipe_options) {
            i.MarkPromiseHandled(&promise);
        }
        i.TraceNativeObject(writable_stream);
        // 6. Return transform["readable"].
        Ok(self.Wrap(readable_stream))
    }
    /// ReadableStream::pipeTo (readable_stream.cc:641-669).
    fn pipeTo(&mut self, destination: HostObjectRef, options: Option<HostValue>) -> IDLResult<HostValue> {
        let i = self.invocation;
        let stream = self.Native::<ReadableStream>()?;
        let destination = NativeFromValue::<WritableStream>(self.store, &HostValue::Object(destination))
            .ok_or_else(|| {
                IDLException::TypeError(
                    "Failed to execute 'pipeTo' on 'ReadableStream': parameter 1 is not of type 'WritableStream'.".into(),
                )
            })?;
        // 1. If ! IsReadableStreamLocked(this) is true, return a promise
        //    rejected with a TypeError exception.
        if stream.IsLocked() {
            return Err(IDLException::TypeError("Cannot pipe a locked stream".into()));
        }
        // 2. If ! IsWritableStreamLocked(destination) is true, return a
        //    promise rejected with a TypeError exception.
        if destination.IsLocked() {
            return Err(IDLException::TypeError("Cannot pipe to a locked stream".into()));
        }
        // 3. Let signal be options["signal"] if it exists.
        let pipe_options = self.PipeOptions("pipeTo", options)?;
        // 4. Return ! ReadableStreamPipeTo(this, destination, ...).
        let promise = PipeToEngine::Start(i, &stream, &destination, pipe_options);
        i.TraceNativeObject(destination);
        Promise(promise)
    }
}

// cpp: third_party/blink/renderer/core/streams/writable_stream.cc
impl WritableStreamImpl for StreamsBinding<'_> {
    /// WritableStream::Create(script_state, underlying_sink, strategy)
    /// (writable_stream.cc:70-100, InitInternal 928-991).
    fn Constructor(&mut self, underlying_sink: Option<HostValue>, strategy: Option<HostValue>) -> IDLResult<HostObjectRef> {
        let abort = self.NewAbortController();
        let stream = writable_stream::Create(
            self.invocation,
            value(underlying_sink.unwrap_or_default()),
            value(strategy.unwrap_or_default()),
            abort,
        )
        .map_err(Thrown)?;
        Ok(self.Wrap(stream))
    }
    /// WritableStream::locked (writable_stream.h).
    fn locked(&self) -> IDLResult<bool> {
        Ok(self.Native::<WritableStream>()?.IsLocked())
    }
    /// WritableStream::abort (writable_stream.cc:116-131).
    fn abort(&mut self, reason: Option<HostValue>) -> IDLResult<HostValue> {
        let stream = self.Native::<WritableStream>()?;
        // 2. If ! IsWritableStreamLocked(this) is true, return a promise
        //    rejected with a TypeError exception.
        if stream.IsLocked() {
            return Err(IDLException::TypeError("Cannot abort a locked stream".into()));
        }
        // 3. Return ! WritableStreamAbort(this, reason).
        Promise(writable_stream::Abort(self.invocation, &stream, value(reason.unwrap_or_default())))
    }
    /// WritableStream::close (writable_stream.cc:133-158).
    fn close(&mut self) -> IDLResult<HostValue> {
        let stream = self.Native::<WritableStream>()?;
        // 2. If ! IsWritableStreamLocked(this) is true, return a promise
        //    rejected with a TypeError exception.
        if stream.IsLocked() {
            return Err(IDLException::TypeError("Cannot close a locked stream".into()));
        }
        // 3. If ! WritableStreamCloseQueuedOrInFlight(this) is true, return a
        //    promise rejected with a TypeError exception.
        if writable_stream::CloseQueuedOrInFlight(&stream) {
            return Err(IDLException::TypeError("Cannot close a closed or closing stream".into()));
        }
        if !self.invocation.ContextIsValid() {
            return Err(IDLException::TypeError("invalid realm".into()));
        }
        // 4. Return ! WritableStreamClose(this).
        Promise(writable_stream::Close(self.invocation, &stream))
    }
    /// WritableStream::getWriter (writable_stream.cc:160-174).
    fn getWriter(&mut self) -> IDLResult<HostObjectRef> {
        let stream = self.Native::<WritableStream>()?;
        // 2. Return ? AcquireWritableStreamDefaultWriter(this).
        let writer = writable_stream::AcquireDefaultWriter(self.invocation, &stream).map_err(Thrown)?;
        Ok(self.Wrap(writer))
    }
}

// cpp: third_party/blink/renderer/core/streams/writable_stream_default_writer.cc
impl WritableStreamDefaultWriterImpl for StreamsBinding<'_> {
    /// WritableStreamDefaultWriter::Create (writable_stream_default_writer.cc:
    /// 42-54).
    fn Constructor(&mut self, stream: HostObjectRef) -> IDLResult<HostObjectRef> {
        let stream = NativeFromValue::<WritableStream>(self.store, &HostValue::Object(stream)).ok_or_else(|| {
            IDLException::TypeError(
                "Failed to construct 'WritableStreamDefaultWriter': parameter 1 is not of type 'WritableStream'.".into(),
            )
        })?;
        let writer = WritableStreamDefaultWriter::Create(self.invocation, &stream).map_err(Thrown)?;
        let wrapped = self.Wrap(writer);
        self.invocation.TraceNativeObject(stream);
        Ok(wrapped)
    }
    fn closed(&self) -> IDLResult<HostValue> {
        Ok(host(&self.Native::<WritableStreamDefaultWriter>()?.closed().0))
    }
    fn desiredSize(&self) -> IDLResult<HostValue> {
        let writer = self.Native::<WritableStreamDefaultWriter>()?;
        match writer.desiredSize(self.invocation).map_err(Thrown)? {
            Some(size) => Ok(HostValue::Number(size)),
            None => Ok(HostValue::Null(JavaScriptNull)),
        }
    }
    fn ready(&self) -> IDLResult<HostValue> {
        Ok(host(&self.Native::<WritableStreamDefaultWriter>()?.ready().0))
    }
    fn abort(&mut self, reason: Option<HostValue>) -> IDLResult<HostValue> {
        let writer = self.Native::<WritableStreamDefaultWriter>()?;
        let promise = WritableStreamDefaultWriter::abort(self.invocation, &writer, value(reason.unwrap_or_default()))
            .map_err(Thrown)?;
        Promise(promise)
    }
    fn close(&mut self) -> IDLResult<HostValue> {
        let writer = self.Native::<WritableStreamDefaultWriter>()?;
        let promise = WritableStreamDefaultWriter::close(self.invocation, &writer).map_err(Thrown)?;
        Promise(promise)
    }
    fn releaseLock(&mut self) -> IDLResult<()> {
        let writer = self.Native::<WritableStreamDefaultWriter>()?;
        WritableStreamDefaultWriter::releaseLock(self.invocation, &writer);
        Ok(())
    }
    fn write(&mut self, chunk: Option<HostValue>) -> IDLResult<HostValue> {
        let writer = self.Native::<WritableStreamDefaultWriter>()?;
        let promise = WritableStreamDefaultWriter::write(self.invocation, &writer, value(chunk.unwrap_or_default()))
            .map_err(Thrown)?;
        Promise(promise)
    }
}

// cpp: third_party/blink/renderer/core/streams/writable_stream_default_controller.cc
impl WritableStreamDefaultControllerImpl for StreamsBinding<'_> {
    /// WritableStreamDefaultController::signal (writable_stream_default_
    /// controller.cc:695-697).
    fn signal(&self) -> IDLResult<HostObjectRef> {
        let controller = self.Native::<WritableStreamDefaultController>()?;
        let signal = controller.signal().ok_or_else(Illegal)?;
        Ok(HostObjectRef {
            id: self.store.EnsureObject(signal),
        })
    }
    fn error(&mut self, e: Option<HostValue>) -> IDLResult<()> {
        let controller = self.Native::<WritableStreamDefaultController>()?;
        WritableStreamDefaultController::error(self.invocation, &controller, value(e.unwrap_or_default()));
        Ok(())
    }
}

// cpp: third_party/blink/renderer/core/streams/transform_stream.cc
impl TransformStreamImpl for StreamsBinding<'_> {
    /// TransformStream::Create(script_state, transformer, writable_strategy,
    /// readable_strategy) (transform_stream.cc:153-169).
    fn Constructor(
        &mut self,
        transformer: Option<HostValue>,
        writable_strategy: Option<HostValue>,
        readable_strategy: Option<HostValue>,
    ) -> IDLResult<HostObjectRef> {
        let abort = self.NewAbortController();
        let stream = transform_stream::Create(
            self.invocation,
            value(transformer.unwrap_or_default()),
            value(writable_strategy.unwrap_or_default()),
            value(readable_strategy.unwrap_or_default()),
            abort,
        )
        .map_err(Thrown)?;
        Ok(self.Wrap(stream))
    }
    fn readable(&self) -> IDLResult<HostObjectRef> {
        let stream = self.Native::<TransformStream>()?.Readable().ok_or_else(Illegal)?;
        Ok(self.Wrap(stream))
    }
    fn writable(&self) -> IDLResult<HostObjectRef> {
        let stream = self.Native::<TransformStream>()?.Writable().ok_or_else(Illegal)?;
        Ok(self.Wrap(stream))
    }
}

// cpp: third_party/blink/renderer/core/streams/transform_stream_default_controller.cc
impl TransformStreamDefaultControllerImpl for StreamsBinding<'_> {
    fn desiredSize(&self) -> IDLResult<Option<f64>> {
        Ok(self.Native::<TransformStreamDefaultController>()?.desiredSize())
    }
    fn enqueue(&mut self, chunk: Option<HostValue>) -> IDLResult<()> {
        let controller = self.Native::<TransformStreamDefaultController>()?;
        TransformStreamDefaultController::enqueue(self.invocation, &controller, value(chunk.unwrap_or_default()))
            .map_err(Thrown)
    }
    fn error(&mut self, reason: Option<HostValue>) -> IDLResult<()> {
        let controller = self.Native::<TransformStreamDefaultController>()?;
        TransformStreamDefaultController::error(self.invocation, &controller, value(reason.unwrap_or_default()));
        Ok(())
    }
    fn terminate(&mut self) -> IDLResult<()> {
        let controller = self.Native::<TransformStreamDefaultController>()?;
        TransformStreamDefaultController::terminate(self.invocation, &controller);
        Ok(())
    }
}

// cpp: third_party/blink/renderer/modules/encoding/text_encoder_stream.cc
impl TextEncoderStreamImpl for StreamsBinding<'_> {
    fn Constructor(&mut self) -> IDLResult<HostObjectRef> {
        let abort = self.NewAbortController();
        let stream = TextEncoderStream::Create(self.invocation, abort).map_err(Thrown)?;
        Ok(self.Wrap(stream))
    }
    /// TextEncoderStream::encoding (text_encoder_stream.cc:170-172).
    fn encoding(&self) -> IDLResult<DOMString> {
        self.Native::<TextEncoderStream>()?;
        Ok(DOMString::Text("utf-8".into()))
    }
    fn readable(&self) -> IDLResult<HostObjectRef> {
        let transform = self.Native::<TextEncoderStream>()?.Transform().clone();
        Ok(self.Wrap(transform.Readable().ok_or_else(Illegal)?))
    }
    fn writable(&self) -> IDLResult<HostObjectRef> {
        let transform = self.Native::<TextEncoderStream>()?.Transform().clone();
        Ok(self.Wrap(transform.Writable().ok_or_else(Illegal)?))
    }
}

// cpp: third_party/blink/renderer/modules/encoding/text_decoder_stream.cc
impl TextDecoderStreamImpl for StreamsBinding<'_> {
    fn Constructor(&mut self, label: DOMString, options: TextDecoderOptions) -> IDLResult<HostObjectRef> {
        let abort = self.NewAbortController();
        let stream = TextDecoderStream::Create(
            self.invocation,
            &label.ToText(),
            options.fatal,
            options.ignoreBOM,
            abort,
        )
        .map_err(Thrown)?;
        Ok(self.Wrap(stream))
    }
    fn encoding(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Native::<TextDecoderStream>()?.Encoding()))
    }
    fn fatal(&self) -> IDLResult<bool> {
        Ok(self.Native::<TextDecoderStream>()?.Fatal())
    }
    fn ignoreBOM(&self) -> IDLResult<bool> {
        Ok(self.Native::<TextDecoderStream>()?.IgnoreBOM())
    }
    fn readable(&self) -> IDLResult<HostObjectRef> {
        let transform = self.Native::<TextDecoderStream>()?.Transform().clone();
        Ok(self.Wrap(transform.Readable().ok_or_else(Illegal)?))
    }
    fn writable(&self) -> IDLResult<HostObjectRef> {
        let transform = self.Native::<TextDecoderStream>()?.Transform().clone();
        Ok(self.Wrap(transform.Writable().ok_or_else(Illegal)?))
    }
}

impl StreamsBinding<'_> {
    /// A CompressionStream (`decompress` false) or DecompressionStream
    /// receiver of the expected interface.
    fn Compression(&self, decompress: bool) -> IDLResult<Rc<CompressionStream>> {
        let stream = self.Native::<CompressionStream>()?;
        if stream.IsDecompression() != decompress {
            return Err(Illegal());
        }
        Ok(stream)
    }
}

// cpp: third_party/blink/renderer/modules/compression/compression_stream.cc
impl CompressionStreamImpl for StreamsBinding<'_> {
    fn Constructor(&mut self, format: DOMString) -> IDLResult<HostObjectRef> {
        let abort = self.NewAbortController();
        let stream = CompressionStream::Create(self.invocation, &format.ToText(), false, abort).map_err(Thrown)?;
        Ok(self.Wrap(stream))
    }
    fn readable(&self) -> IDLResult<HostObjectRef> {
        let transform = self.Compression(false)?.Transform().clone();
        Ok(self.Wrap(transform.Readable().ok_or_else(Illegal)?))
    }
    fn writable(&self) -> IDLResult<HostObjectRef> {
        let transform = self.Compression(false)?.Transform().clone();
        Ok(self.Wrap(transform.Writable().ok_or_else(Illegal)?))
    }
}

// cpp: third_party/blink/renderer/modules/compression/decompression_stream.cc
impl DecompressionStreamImpl for StreamsBinding<'_> {
    fn Constructor(&mut self, format: DOMString) -> IDLResult<HostObjectRef> {
        let abort = self.NewAbortController();
        let stream = CompressionStream::Create(self.invocation, &format.ToText(), true, abort).map_err(Thrown)?;
        Ok(self.Wrap(stream))
    }
    fn readable(&self) -> IDLResult<HostObjectRef> {
        let transform = self.Compression(true)?.Transform().clone();
        Ok(self.Wrap(transform.Readable().ok_or_else(Illegal)?))
    }
    fn writable(&self) -> IDLResult<HostObjectRef> {
        let transform = self.Compression(true)?.Transform().clone();
        Ok(self.Wrap(transform.Writable().ok_or_else(Illegal)?))
    }
}

// cpp: third_party/blink/renderer/core/streams/readable_stream_default_controller.cc
impl ReadableStreamDefaultControllerImpl for StreamsBinding<'_> {
    /// ReadableStreamDefaultController::desiredSize
    /// (readable_stream_default_controller.h, GetDesiredSize).
    fn desiredSize(&self) -> IDLResult<Option<f64>> {
        Ok(self.Native::<ReadableStreamDefaultController>()?.GetDesiredSize())
    }
    fn close(&mut self) -> IDLResult<()> {
        let controller = self.Native::<ReadableStreamDefaultController>()?;
        ReadableStreamDefaultController::close(self.invocation, &controller).map_err(Thrown)
    }
    fn enqueue(&mut self, chunk: Option<HostValue>) -> IDLResult<()> {
        let controller = self.Native::<ReadableStreamDefaultController>()?;
        ReadableStreamDefaultController::enqueue(
            self.invocation,
            &controller,
            value(chunk.unwrap_or_default()),
        )
        .map_err(Thrown)
    }
    fn error(&mut self, e: Option<HostValue>) -> IDLResult<()> {
        let controller = self.Native::<ReadableStreamDefaultController>()?;
        ReadableStreamDefaultController::error(
            self.invocation,
            &controller,
            value(e.unwrap_or_default()),
        );
        Ok(())
    }
}

// cpp: third_party/blink/renderer/core/streams/readable_stream_default_reader.cc
// and readable_stream_generic_reader.cc
impl ReadableStreamDefaultReaderImpl for StreamsBinding<'_> {
    /// ReadableStreamDefaultReader::ReadableStreamDefaultReader
    /// (readable_stream_default_reader.cc:68-78).
    fn Constructor(&mut self, stream: HostObjectRef) -> IDLResult<HostObjectRef> {
        let stream = NativeFromValue::<ReadableStream>(self.store, &HostValue::Object(stream))
            .ok_or_else(|| {
                IDLException::TypeError(
                    "Failed to construct 'ReadableStreamDefaultReader': parameter 1 is not of type 'ReadableStream'.".into(),
                )
            })?;
        let reader = ReadableStreamDefaultReader::new();
        // 1. Perform ? SetUpReadableStreamDefaultReader(this, stream).
        ReadableStreamDefaultReader::SetUpDefaultReader(self.invocation, &reader, &stream)
            .map_err(Thrown)?;
        let wrapped = self.Wrap(reader);
        self.invocation.TraceNativeObject(stream);
        Ok(wrapped)
    }
    fn read(&mut self) -> IDLResult<HostValue> {
        let reader = self.Native::<ReadableStreamDefaultReader>()?;
        let promise = ReadableStreamDefaultReader::read(self.invocation, &reader).map_err(Thrown)?;
        Ok(host(&promise.0))
    }
    fn releaseLock(&mut self) -> IDLResult<()> {
        let reader = self.Native::<ReadableStreamDefaultReader>()?;
        // The stream loses its reader: publish its Trace before the reader's
        // back pointer is gone.
        let stream = reader.Stream();
        ReadableStreamDefaultReader::releaseLock(self.invocation, &reader);
        if let Some(stream) = stream {
            self.invocation.TraceNativeObject(stream);
        }
        Ok(())
    }
    /// ReadableStreamGenericReader::closed.
    fn closed(&self) -> IDLResult<HostValue> {
        let reader = self.Native::<ReadableStreamDefaultReader>()?;
        reader.closed().map(|promise| host(&promise.0)).ok_or_else(NoPromise)
    }
    /// ReadableStreamGenericReader::cancel.
    fn cancel(&mut self, reason: Option<HostValue>) -> IDLResult<HostValue> {
        let reader = self.Native::<ReadableStreamDefaultReader>()?;
        let promise = ReadableStreamDefaultReader::cancel(
            self.invocation,
            &reader,
            value(reason.unwrap_or_default()),
        )
        .map_err(Thrown)?;
        Promise(promise)
    }
}

impl StreamsBinding<'_> {
    fn Buffers(&self) -> IDLResult<&ArrayBuffers> {
        self.array_buffers
            .as_ref()
            .ok_or_else(|| IDLException::TypeError("The realm's ArrayBuffer operations are unavailable".into()))
    }
}

// cpp: third_party/blink/renderer/core/streams/readable_byte_stream_controller.cc
impl ReadableByteStreamControllerImpl for StreamsBinding<'_> {
    fn byobRequest(&self) -> IDLResult<Option<HostObjectRef>> {
        let controller = self.Native::<ReadableByteStreamController>()?;
        let request = ReadableByteStreamController::byobRequest(self.invocation, &controller).map_err(Thrown)?;
        Ok(request.map(|request| self.Wrap(request)))
    }
    fn desiredSize(&self) -> IDLResult<Option<f64>> {
        Ok(self.Native::<ReadableByteStreamController>()?.desiredSize())
    }
    fn close(&mut self) -> IDLResult<()> {
        let controller = self.Native::<ReadableByteStreamController>()?;
        ReadableByteStreamController::close(self.invocation, &controller).map_err(Thrown)
    }
    fn enqueue(&mut self, chunk: IDLBufferView) -> IDLResult<()> {
        let controller = self.Native::<ReadableByteStreamController>()?;
        ReadableByteStreamController::enqueue(self.invocation, &controller, &value(chunk.0)).map_err(Thrown)
    }
    fn error(&mut self, e: Option<HostValue>) -> IDLResult<()> {
        let controller = self.Native::<ReadableByteStreamController>()?;
        ReadableByteStreamController::error(self.invocation, &controller, value(e.unwrap_or_default()));
        Ok(())
    }
}

// cpp: third_party/blink/renderer/core/streams/readable_stream_byob_reader.cc
// and readable_stream_generic_reader.cc
impl ReadableStreamBYOBReaderImpl for StreamsBinding<'_> {
    /// ReadableStreamBYOBReader::ReadableStreamBYOBReader
    /// (readable_stream_byob_reader.cc).
    fn Constructor(&mut self, stream: HostObjectRef) -> IDLResult<HostObjectRef> {
        let stream = NativeFromValue::<ReadableStream>(self.store, &HostValue::Object(stream))
            .ok_or_else(|| {
                IDLException::TypeError(
                    "Failed to construct 'ReadableStreamBYOBReader': parameter 1 is not of type 'ReadableStream'.".into(),
                )
            })?;
        let reader = ReadableStreamBYOBReader::new();
        // 1. Perform ? SetUpReadableStreamBYOBReader(this, stream).
        ReadableStreamBYOBReader::SetUpBYOBReader(self.invocation, &reader, &stream).map_err(Thrown)?;
        let wrapped = self.Wrap(reader);
        self.invocation.TraceNativeObject(stream);
        Ok(wrapped)
    }
    fn read(&mut self, view: IDLBufferView, options: ReadableStreamBYOBReaderReadOptions) -> IDLResult<HostValue> {
        let reader = self.Native::<ReadableStreamBYOBReader>()?;
        let buffers = self.Buffers()?.clone();
        let promise =
            ReadableStreamBYOBReader::read(self.invocation, &reader, &buffers, &value(view.0), options.min)
                .map_err(Thrown)?;
        Ok(host(&promise.0))
    }
    fn releaseLock(&mut self) -> IDLResult<()> {
        let reader = self.Native::<ReadableStreamBYOBReader>()?;
        let stream = reader.Stream();
        ReadableStreamBYOBReader::releaseLock(self.invocation, &reader);
        if let Some(stream) = stream {
            self.invocation.TraceNativeObject(stream);
        }
        Ok(())
    }
    fn closed(&self) -> IDLResult<HostValue> {
        let reader = self.Native::<ReadableStreamBYOBReader>()?;
        reader.closed().map(|promise| host(&promise.0)).ok_or_else(NoPromise)
    }
    fn cancel(&mut self, reason: Option<HostValue>) -> IDLResult<HostValue> {
        let reader = self.Native::<ReadableStreamBYOBReader>()?;
        let promise = ReadableStreamBYOBReader::cancel(
            self.invocation,
            &reader,
            value(reason.unwrap_or_default()),
        )
        .map_err(Thrown)?;
        Promise(promise)
    }
}

// cpp: third_party/blink/renderer/core/streams/readable_stream_byob_request.cc
impl ReadableStreamBYOBRequestImpl for StreamsBinding<'_> {
    fn view(&self) -> IDLResult<HostValue> {
        let request = self.Native::<ReadableStreamBYOBRequest>()?;
        Ok(request
            .view()
            .map_or(HostValue::Null(javascript::javascript_runtime::JavaScriptNull), |view| host(&view)))
    }
    fn respond(&mut self, bytes_written: u64) -> IDLResult<()> {
        let request = self.Native::<ReadableStreamBYOBRequest>()?;
        ReadableStreamBYOBRequest::respond(self.invocation, &request, bytes_written).map_err(Thrown)
    }
    fn respondWithNewView(&mut self, view: IDLBufferView) -> IDLResult<()> {
        let request = self.Native::<ReadableStreamBYOBRequest>()?;
        ReadableStreamBYOBRequest::respondWithNewView(self.invocation, &request, &value(view.0)).map_err(Thrown)
    }
}