//! Writable streams, transforms, codecs and the ReadableStream pipe algorithms.
//! All of these use the same ScriptInvocation and native wrapper store as readers.
use super::*;
use crate::idl;
use javascript::javascript_runtime::HostResult;
use webapi_bindings::idl::IDLOperation;
use crate::streams::pipe_to_engine::{PipeOptions, PipeToEngine};
use crate::streams::transform_stream::{self, TransformStream, TransformStreamDefaultController};
use crate::streams::writable_stream::{self, WritableStream};
use crate::streams::writable_stream_default_controller::WritableStreamDefaultController;
use crate::streams::writable_stream_default_writer::WritableStreamDefaultWriter;
use crate::compression_streams::CompressionStream;
use crate::encoding_streams::{TextDecoderStream, TextEncoderStream};
use crate::idl::{
    CompressionStreamImpl, DecompressionStreamImpl,
    TextDecoderOptions, TextDecoderStreamImpl, TextEncoderStreamImpl, TransformStreamDefaultControllerImpl,
    TransformStreamImpl, WritableStreamDefaultControllerImpl, WritableStreamDefaultWriterImpl,
    WritableStreamImpl,
};
use interaction::abort::AbortController;
use javascript::javascript_runtime::JavaScriptNull;
use webapi_bindings::idl::DOMString;

impl StreamsBinding<'_> {
    pub(crate) fn DispatchPipe(
        &mut self,
        interface: &str,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        match interface {
            "WritableStream" => idl::DispatchWritableStream(self, operation, member, arguments),
            "WritableStreamDefaultWriter" => {
                idl::DispatchWritableStreamDefaultWriter(self, operation, member, arguments)
            }
            "WritableStreamDefaultController" => {
                idl::DispatchWritableStreamDefaultController(self, operation, member, arguments)
            }
            "TransformStream" => idl::DispatchTransformStream(self, operation, member, arguments),
            "TransformStreamDefaultController" => {
                idl::DispatchTransformStreamDefaultController(self, operation, member, arguments)
            }
            "TextEncoderStream" => idl::DispatchTextEncoderStream(self, operation, member, arguments),
            "TextDecoderStream" => idl::DispatchTextDecoderStream(self, operation, member, arguments),
            "CompressionStream" => idl::DispatchCompressionStream(self, operation, member, arguments),
            "DecompressionStream" => {
                idl::DispatchDecompressionStream(self, operation, member, arguments)
            }
            _ => None,
        }
    }

    pub(super) fn PipeOwner(any: Rc<dyn Any>) -> Option<Rc<dyn ScriptNativeObject>> {
        if let Ok(writer) = any.clone().downcast::<WritableStreamDefaultWriter>() {
            writer.OwnerWritableStream().map(|stream| stream as Rc<dyn ScriptNativeObject>)
        } else if let Ok(controller) = any.clone().downcast::<WritableStreamDefaultController>() {
            controller.Stream().map(|stream| stream as Rc<dyn ScriptNativeObject>)
        } else if let Ok(controller) = any.downcast::<TransformStreamDefaultController>() {
            controller.Stream().map(|stream| stream as Rc<dyn ScriptNativeObject>)
        } else {
            None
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

    /// PipeOptions::PipeOptions (pipe_options.cc) over the converted
    /// StreamPipeOptions dictionary.
    fn PipeOptions(&self, options: StreamPipeOptions) -> IDLResult<PipeOptions> {
        let signal = match options.signal {
            None => None,
            Some(signal) => Some(
                self.store
                    .SignalFromValue(&HostValue::Object(signal))
                    .ok_or_else(Illegal)?,
            ),
        };
        Ok(PipeOptions {
            prevent_close: options.preventClose,
            prevent_abort: options.preventAbort,
            prevent_cancel: options.preventCancel,
            signal,
        })
    }

    /// ReadableStream::pipeThrough (readable_stream.cc:587-630). The
    /// generated ReadableWritablePair conversion brand-checks both members.
    pub(super) fn PipeThrough(
        &mut self,
        transform: ReadableWritablePair,
        options: StreamPipeOptions,
    ) -> IDLResult<HostObjectRef> {
        let i = self.invocation;
        let stream = self.Native::<ReadableStream>()?;
        let readable_stream =
            NativeFromValue::<ReadableStream>(self.store, &HostValue::Object(transform.readable))
                .ok_or_else(Illegal)?;
        let writable_stream =
            NativeFromValue::<WritableStream>(self.store, &HostValue::Object(transform.writable))
                .ok_or_else(Illegal)?;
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
        let pipe_options = self.PipeOptions(options)?;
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
    pub(super) fn PipeTo(&mut self, destination: HostObjectRef, options: StreamPipeOptions) -> IDLResult<HostValue> {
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
        let pipe_options = self.PipeOptions(options)?;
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
        let stream = CompressionStream::Create(
            self.invocation, &format.ToText(), false, self.store.Preferences().gzip_os_code, abort,
        ).map_err(Thrown)?;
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
        let stream = CompressionStream::Create(
            self.invocation, &format.ToText(), true, self.store.Preferences().gzip_os_code, abort,
        ).map_err(Thrown)?;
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
