//! The generated ReadableStream, ReadableStreamDefaultController and
//! ReadableStreamDefaultReader members (idl/readable_stream*.idl) over the
//! natives of this module, in the Window's ScriptState invocation
//! ([CallWith=ScriptState]).

use super::readable_stream::{self, ReadableStream};
use super::readable_stream_default_controller::ReadableStreamDefaultController;
use super::readable_stream_default_reader::ReadableStreamDefaultReader;
use crate::idl::{
    ReadableStreamDefaultControllerImpl, ReadableStreamDefaultReaderImpl,
    ReadableStreamGetReaderOptions, ReadableStreamImpl,
};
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
        let stream: Option<Rc<ReadableStream>> = if let Ok(stream) = any.clone().downcast::<ReadableStream>() {
            Some(stream)
        } else if let Ok(reader) = any.clone().downcast::<ReadableStreamDefaultReader>() {
            reader.Stream()
        } else if let Ok(controller) = any.downcast::<ReadableStreamDefaultController>() {
            controller.Stream()
        } else {
            None
        };
        self.invocation.TraceNativeObject(object);
        if let Some(stream) = stream {
            self.invocation.TraceNativeObject(stream);
        }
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
            // AcquireBYOBReader -> ReadableStreamBYOBReader::SetUpBYOBReader
            // (readable_stream_byob_reader.cc:268-295): every stream here
            // has a ReadableStreamDefaultController.
            if stream.IsLocked() {
                return Err(IDLException::TypeError(
                    "ReadableStreamBYOBReader constructor can only accept readable streams that are not yet locked to a reader".into(),
                ));
            }
            return Err(IDLException::TypeError(
                "Cannot use a BYOB reader with a non-byte stream".into(),
            ));
        }
        let reader = readable_stream::AcquireDefaultReader(self.invocation, &stream).map_err(Thrown)?;
        Ok(self.Wrap(reader))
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
