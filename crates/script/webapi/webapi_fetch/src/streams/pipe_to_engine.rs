//! PipeToEngine (Blink core/streams/pipe_to_engine.cc / .h and
//! pipe_options.cc at 6c1d401f): ReadableStreamPipeTo over a default reader
//! and a default writer.
//!
//! The engine is a native object of the Window's store with no interface
//! of its own: the promise reactions and the read request keep it (their
//! Members), and its Trace reaches the reader, the writer and their
//! streams.

use super::miscellaneous_operations::ToResolvedUndefinedPromise;
use super::readable_stream::{self, ReadableStream, State};
use super::readable_stream_default_reader::{ReadRequest, ReadableStreamDefaultReader};
use super::stream_promise::{StreamPromiseResolver, Then, ThenDerived, WaitForAll};
use super::writable_stream::{self, Units, WritableStream};
use super::writable_stream_default_writer::WritableStreamDefaultWriter;
use interaction::abort::{AbortAlgorithm, AbortSignal, AbortSignalInvocation, AlgorithmHandle, ScriptAbortInvocation};
use interaction::script::{NativeMicrotask, ScriptInvocation, ScriptNativeObject, ScriptPromise, Value};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    rc::Rc,
};

/// PipeOptions (pipe_options.cc): StreamPipeOptions' members.
#[derive(Default)]
pub struct PipeOptions {
    pub prevent_close: bool,
    pub prevent_abort: bool,
    pub prevent_cancel: bool,
    pub signal: Option<Rc<AbortSignal>>,
}

/// The shutdown actions (PipeToEngine::Action).
#[derive(Clone, Copy)]
enum Action {
    AbortAlgorithm,
    WritableStreamAbort,
    ReadableStreamCancel,
    WriterCloseWithErrorPropagation,
}

/// PipeToEngine (pipe_to_engine.h).
pub struct PipeToEngine {
    pipe_options: PipeOptions,
    readable: Rc<ReadableStream>,
    destination: Rc<WritableStream>,
    reader: RefCell<Option<Rc<ReadableStreamDefaultReader>>>,
    writer: RefCell<Option<Rc<WritableStreamDefaultWriter>>>,
    promise: RefCell<Option<Rc<StreamPromiseResolver>>>,
    last_write: RefCell<Option<ScriptPromise>>,
    shutdown_error: RefCell<Option<Value>>,
    shutdown_action: Cell<Option<Action>>,
    abort_handle: RefCell<Option<Rc<AlgorithmHandle>>>,
    is_reading: Cell<bool>,
    is_shutting_down: Cell<bool>,
}

impl ScriptNativeObject for PipeToEngine {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        // An internal object (no interface object, no prototype).
        "PipeToEngine"
    }
    // PipeToEngine::Trace.
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        if let Some(promise) = &*self.promise.borrow() {
            promise.VisitScriptValues(visit);
        }
        if let Some(write) = &*self.last_write.borrow() {
            visit(write.0.clone());
        }
        if let Some(error) = self.shutdown_error.borrow().clone() {
            visit(error);
        }
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        visit(self.readable.clone());
        visit(self.destination.clone());
        if let Some(reader) = self.reader.borrow().clone() {
            visit(reader);
        }
        if let Some(writer) = self.writer.borrow().clone() {
            visit(writer);
        }
        if let Some(signal) = self.pipe_options.signal.clone() {
            visit(signal);
        }
    }
}

/// PipeToEngine::PipeToAbortAlgorithm (pipe_to_engine.cc:25-42).
struct PipeToAbortAlgorithm {
    engine: Rc<PipeToEngine>,
}

impl AbortAlgorithm for PipeToAbortAlgorithm {
    fn Run(&self, invocation: &dyn AbortSignalInvocation) {
        // The algorithm runs where the signal is aborted; it needs the
        // ScriptState that listener invocation lends.
        let Some(i) = invocation.EventListenerInvoker().ScriptInvocation() else {
            return;
        };
        PipeToEngine::AbortAlgorithm(&self.engine, i);
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        visit(self.engine.clone());
    }
}

/// PipeToEngine::PipeToReadRequest (pipe_to_engine.cc:44-85).
struct PipeToReadRequest {
    engine: Rc<PipeToEngine>,
}

/// The microtask ChunkSteps enqueues (ReadRequestChunkStepsBody).
struct ChunkStepsBody {
    engine: Rc<PipeToEngine>,
    chunk: Value,
}

impl NativeMicrotask for ChunkStepsBody {
    fn Run(&self, i: &dyn ScriptInvocation) {
        PipeToEngine::ReadRequestChunkStepsBody(&self.engine, i, self.chunk.clone());
    }
    fn Captures(&self) -> Vec<Rc<dyn ScriptNativeObject>> {
        vec![self.engine.clone() as Rc<dyn ScriptNativeObject>]
    }
}

impl ReadRequest for PipeToReadRequest {
    fn ChunkSteps(&self, i: &dyn ScriptInvocation, chunk: Value) {
        let _ = i.EnqueueMicrotask(Rc::new(ChunkStepsBody {
            engine: self.engine.clone(),
            chunk,
        }));
    }
    fn CloseSteps(&self, i: &dyn ScriptInvocation) {
        PipeToEngine::ReadableClosed(&self.engine, i);
    }
    fn ErrorSteps(&self, i: &dyn ScriptInvocation, _e: Value) {
        let engine = &self.engine;
        engine.is_reading.set(false);
        if engine.is_shutting_down.get() {
            // Called during shutdown when the lock is released.
            return;
        }
        let error = engine.readable.GetStoredError(i);
        PipeToEngine::ReadableError(engine, i, error);
    }
    fn VisitScriptValues(&self, _visit: &mut dyn FnMut(Value)) {}
}

fn Captures(engine: &Rc<PipeToEngine>) -> Vec<Rc<dyn ScriptNativeObject>> {
    vec![engine.clone() as Rc<dyn ScriptNativeObject>]
}

impl PipeToEngine {
    /// ReadableStream::PipeTo (readable_stream.cc:1002-1015) and
    /// PipeToEngine::Start (pipe_to_engine.cc:145-240). `None` only when the
    /// realm cannot create a promise.
    pub fn Start(
        i: &dyn ScriptInvocation,
        readable: &Rc<ReadableStream>,
        destination: &Rc<WritableStream>,
        pipe_options: PipeOptions,
    ) -> Option<ScriptPromise> {
        let engine = Rc::new(Self {
            pipe_options,
            readable: readable.clone(),
            destination: destination.clone(),
            reader: RefCell::new(None),
            writer: RefCell::new(None),
            promise: RefCell::new(None),
            last_write: RefCell::new(None),
            shutdown_error: RefCell::new(None),
            shutdown_action: Cell::new(None),
            abort_handle: RefCell::new(None),
            is_reading: Cell::new(false),
            is_shutting_down: Cell::new(false),
        });
        // 9. Let reader be ! AcquireReadableStreamDefaultReader(source).
        let reader = readable_stream::AcquireDefaultReader(i, readable).ok()?;
        *engine.reader.borrow_mut() = Some(reader.clone());
        // 10. Let writer be ! AcquireWritableStreamDefaultWriter(dest).
        let writer = writable_stream::AcquireDefaultWriter(i, destination).ok()?;
        *engine.writer.borrow_mut() = Some(writer.clone());
        // 11. Set source.[[disturbed]] to true.
        readable.is_disturbed.set(true);
        // 13. Let promise be a new promise.
        let promise = StreamPromiseResolver::Create(i)?;
        *engine.promise.borrow_mut() = Some(promise.clone());
        i.TraceNativeObject(engine.clone());

        // 14. If signal is not undefined,
        if let Some(signal) = engine.pipe_options.signal.clone() {
            // b. If signal is aborted, perform abortAlgorithm and return
            //    promise.
            if signal.Aborted() {
                Self::AbortAlgorithm(&engine, i);
                return Some(promise.Promise());
            }
            // c. Add abortAlgorithm to signal.
            let handle = signal.AddScopedAlgorithm(Rc::new(PipeToAbortAlgorithm {
                engine: engine.clone(),
            }));
            *engine.abort_handle.borrow_mut() = handle;
        }

        // 15. In parallel ...
        if Self::CheckInitialState(&engine, i) {
            // Errors and closing propagated forward while not reading.
            if let Some(closed) = reader.closed() {
                let (on_closed, on_error) = (engine.clone(), engine.clone());
                Then(
                    i,
                    &closed,
                    Captures(&engine),
                    move |i, _| Self::OnReaderClosed(&on_closed, i),
                    move |i, error| Self::ReadableError(&on_error, i, error),
                );
            }
            // Errors propagated backward while not writing.
            let on_error = engine.clone();
            Then(
                i,
                &writer.closed(),
                Captures(&engine),
                |_, _| {},
                move |i, error| Self::WritableError(&on_error, i, error),
            );
            // Start the main read / write loop.
            Self::HandleNextEvent(&engine, i);
        }

        // 16. Return promise.
        Some(promise.Promise())
    }

    fn Writer(&self) -> Option<Rc<WritableStreamDefaultWriter>> {
        self.writer.borrow().clone()
    }

    /// PipeToEngine::CheckInitialState (pipe_to_engine.cc:242-282).
    fn CheckInitialState(engine: &Rc<Self>, i: &dyn ScriptInvocation) -> bool {
        let state = engine.readable.state.get();
        // a. Errors must be propagated forward.
        if state == State::Errored {
            let error = engine.readable.GetStoredError(i);
            Self::ReadableError(engine, i, error);
            return false;
        }
        // 2. Errors must be propagated backward.
        if engine.destination.IsErrored() {
            let error = engine.destination.GetStoredError(i);
            Self::WritableError(engine, i, error);
            return false;
        }
        // 3. Closing must be propagated forward.
        if state == State::Closed {
            Self::ReadableClosed(engine, i);
            return false;
        }
        // 4. Closing must be propagated backward.
        if engine.destination.IsClosingOrClosed() {
            Self::WritableStartedClosed(engine, i);
            return false;
        }
        true
    }

    /// PipeToEngine::AbortAlgorithm (pipe_to_engine.cc:284-294).
    fn AbortAlgorithm(engine: &Rc<Self>, i: &dyn ScriptInvocation) {
        // i. Let error be signal's abort reason.
        let Some(signal) = engine.pipe_options.signal.clone() else {
            return;
        };
        let error = signal.Reason(&ScriptAbortInvocation(i));
        // v. Shutdown with an action consisting of getting a promise to wait
        //    for all of the actions in actions, and with error.
        Self::ShutdownWithAction(engine, i, Action::AbortAlgorithm, Some(error));
    }

    /// PipeToEngine::AbortAlgorithmAction (pipe_to_engine.cc:296-327).
    fn AbortAlgorithmAction(engine: &Rc<Self>, i: &dyn ScriptInvocation) -> Option<ScriptPromise> {
        let error = engine.ShutdownError(i);
        // ii. Let actions be an empty ordered set.
        let mut actions = Vec::new();
        // iii. If preventAbort is false and dest.[[state]] is "writable",
        //      WritableStreamAbort(dest, error).
        if !engine.pipe_options.prevent_abort && engine.destination.IsWritable() {
            actions.extend(writable_stream::Abort(i, &engine.destination, error.clone()));
        }
        // iv. If preventCancel is false and source.[[state]] is "readable",
        //     ReadableStreamCancel(source, error).
        if !engine.pipe_options.prevent_cancel && engine.readable.IsReadable() {
            actions.extend(readable_stream::Cancel(i, &engine.readable, error));
        }
        WaitForAll(i, actions)
    }

    /// PipeToEngine::HandleNextEvent (pipe_to_engine.cc:329-362).
    fn HandleNextEvent(engine: &Rc<Self>, i: &dyn ScriptInvocation) {
        if engine.is_shutting_down.get() {
            return;
        }
        let Some(writer) = engine.Writer() else {
            return;
        };
        let Some(desired_size) = writer.GetDesiredSizeInternal() else {
            // abort() is queued but not started: the writer's closed
            // rejection handler cancels the pipe once [[storedError]] is set.
            return;
        };
        if desired_size <= 0.0 {
            // Wait for backpressure to go away.
            let (on_ready, on_error) = (engine.clone(), engine.clone());
            Then(
                i,
                &writer.ready(),
                Captures(engine),
                move |i, _| Self::HandleNextEvent(&on_ready, i),
                move |i, error| Self::WritableError(&on_error, i, error),
            );
            return;
        }
        engine.is_reading.set(true);
        let Some(reader) = engine.reader.borrow().clone() else {
            return;
        };
        ReadableStreamDefaultReader::Read(
            i,
            &reader,
            Rc::new(PipeToReadRequest {
                engine: engine.clone(),
            }),
        );
    }

    /// PipeToEngine::ReadRequestChunkStepsBody (pipe_to_engine.cc:364-374).
    fn ReadRequestChunkStepsBody(engine: &Rc<Self>, i: &dyn ScriptInvocation, chunk: Value) {
        engine.is_reading.set(false);
        let Some(writer) = engine.Writer() else {
            return;
        };
        if let Some(write) = WritableStreamDefaultWriter::Write(i, &writer, chunk) {
            let on_error = engine.clone();
            Then(
                i,
                &write,
                Captures(engine),
                |_, _| {},
                move |i, error| Self::WritableError(&on_error, i, error),
            );
            *engine.last_write.borrow_mut() = Some(write);
        }
        i.TraceNativeObject(engine.clone());
        Self::HandleNextEvent(engine, i);
    }

    /// PipeToEngine::OnReaderClosed (pipe_to_engine.cc:376-380).
    fn OnReaderClosed(engine: &Rc<Self>, i: &dyn ScriptInvocation) {
        if !engine.is_reading.get() {
            Self::ReadableClosed(engine, i);
        }
    }

    /// PipeToEngine::ReadableError (pipe_to_engine.cc:382-401).
    fn ReadableError(engine: &Rc<Self>, i: &dyn ScriptInvocation, error: Value) {
        if engine.is_shutting_down.get() {
            return;
        }
        // a. If preventAbort is false, shutdown with an action of !
        //    WritableStreamAbort(dest, source.[[storedError]]) and with
        //    source.[[storedError]].
        if !engine.pipe_options.prevent_abort {
            Self::ShutdownWithAction(engine, i, Action::WritableStreamAbort, Some(error));
        } else {
            // b. Otherwise, shutdown with source.[[storedError]].
            Self::Shutdown(engine, i, Some(error));
        }
    }

    /// PipeToEngine::WritableError (pipe_to_engine.cc:403-422).
    fn WritableError(engine: &Rc<Self>, i: &dyn ScriptInvocation, error: Value) {
        if engine.is_shutting_down.get() {
            return;
        }
        // a. If preventCancel is false, shutdown with an action of !
        //    ReadableStreamCancel(source, dest.[[storedError]]) and with
        //    dest.[[storedError]].
        if !engine.pipe_options.prevent_cancel {
            Self::ShutdownWithAction(engine, i, Action::ReadableStreamCancel, Some(error));
        } else {
            // b. Otherwise, shutdown with dest.[[storedError]].
            Self::Shutdown(engine, i, Some(error));
        }
    }

    /// PipeToEngine::ReadableClosed (pipe_to_engine.cc:424-436).
    fn ReadableClosed(engine: &Rc<Self>, i: &dyn ScriptInvocation) {
        // a. If preventClose is false, shutdown with an action of !
        //    WritableStreamDefaultWriterCloseWithErrorPropagation(writer).
        if !engine.pipe_options.prevent_close {
            Self::ShutdownWithAction(engine, i, Action::WriterCloseWithErrorPropagation, None);
        } else {
            // b. Otherwise, shutdown.
            Self::Shutdown(engine, i, None);
        }
    }

    /// PipeToEngine::WritableStartedClosed (pipe_to_engine.cc:438-455).
    fn WritableStartedClosed(engine: &Rc<Self>, i: &dyn ScriptInvocation) {
        // b. Let destClosed be a new TypeError.
        let dest_closed = i.TypeError(&Units("Destination stream closed"));
        // c. If preventCancel is false, shutdown with an action of !
        //    ReadableStreamCancel(source, destClosed) and with destClosed.
        if !engine.pipe_options.prevent_cancel {
            Self::ShutdownWithAction(engine, i, Action::ReadableStreamCancel, Some(dest_closed));
        } else {
            // d. Otherwise, shutdown with destClosed.
            Self::Shutdown(engine, i, Some(dest_closed));
        }
    }

    /// PipeToEngine::ShutdownWithAction (pipe_to_engine.cc:457-504).
    fn ShutdownWithAction(engine: &Rc<Self>, i: &dyn ScriptInvocation, action: Action, original_error: Option<Value>) {
        // a. If shuttingDown is true, abort these substeps.
        if engine.is_shutting_down.replace(true) {
            return;
        }
        // b. Set shuttingDown to true (above).
        engine.shutdown_action.set(Some(action));
        if let Some(error) = original_error {
            *engine.shutdown_error.borrow_mut() = Some(error);
        }
        i.TraceNativeObject(engine.clone());
        // c. If dest.[[state]] is "writable" and !
        //    WritableStreamCloseQueuedOrInFlight(dest) is false,
        let p = if engine.ShouldWriteQueuedChunks() {
            // i-ii. Wait until every chunk that has been read has been
            //       written, then perform the action.
            let Some(written) = Self::WriteQueuedChunks(engine, i) else {
                return;
            };
            let invoke = engine.clone();
            ThenDerived(
                i,
                &written,
                Captures(engine),
                move |i, _| match Self::InvokeShutdownAction(&invoke, i) {
                    Some(promise) => Ok(promise.0),
                    None => Ok(i.Undefined()),
                },
                |_, reason| Err(reason),
            )
        } else {
            // d. Let p be the result of performing action.
            Self::InvokeShutdownAction(engine, i)
        };
        let Some(p) = p else {
            return;
        };
        // e. Upon fulfillment of p, finalize, passing along originalError if
        //    it was given.
        // f. Upon rejection of p with reason newError, finalize with newError.
        let (on_fulfilled, on_rejected) = (engine.clone(), engine.clone());
        Then(
            i,
            &p,
            Captures(engine),
            move |i, _| Self::FinalizeWithOriginalErrorIfSet(&on_fulfilled, i),
            move |i, new_error| Self::Finalize(&on_rejected, i, Some(new_error)),
        );
    }

    /// PipeToEngine::Shutdown (pipe_to_engine.cc:506-538).
    fn Shutdown(engine: &Rc<Self>, i: &dyn ScriptInvocation, error: Option<Value>) {
        // a. If shuttingDown is true, abort these substeps.
        // b. Set shuttingDown to true.
        if engine.is_shutting_down.replace(true) {
            return;
        }
        // c. If dest.[[state]] is "writable" and !
        //    WritableStreamCloseQueuedOrInFlight(dest) is false,
        if engine.ShouldWriteQueuedChunks() {
            if let Some(error) = error {
                *engine.shutdown_error.borrow_mut() = Some(error);
            }
            i.TraceNativeObject(engine.clone());
            // i-ii. Wait until every chunk that has been read has been
            //       written. d. Finalize, passing along error if it was given.
            if let Some(written) = Self::WriteQueuedChunks(engine, i) {
                let on_written = engine.clone();
                Then(
                    i,
                    &written,
                    Captures(engine),
                    move |i, _| Self::FinalizeWithOriginalErrorIfSet(&on_written, i),
                    |_, _| {},
                );
            }
        } else {
            // d. Finalize, passing along error if it was given.
            Self::Finalize(engine, i, error);
        }
    }

    /// PipeToEngine::FinalizeWithOriginalErrorIfSet (pipe_to_engine.cc:
    /// 540-546).
    fn FinalizeWithOriginalErrorIfSet(engine: &Rc<Self>, i: &dyn ScriptInvocation) {
        let error = engine.shutdown_error.borrow().clone();
        Self::Finalize(engine, i, error);
    }

    /// PipeToEngine::Finalize (pipe_to_engine.cc:552-591).
    fn Finalize(engine: &Rc<Self>, i: &dyn ScriptInvocation, error: Option<Value>) {
        // a. Perform ! WritableStreamDefaultWriterRelease(writer).
        if let Some(writer) = engine.Writer() {
            WritableStreamDefaultWriter::Release(i, &writer);
        }
        // c. Otherwise, perform ! ReadableStreamDefaultReaderRelease(reader).
        let reader = engine.reader.borrow().clone();
        if let Some(reader) = reader {
            ReadableStreamDefaultReader::Release(i, &reader);
        }
        // d. If signal is not undefined, remove abortAlgorithm from signal.
        let handle = engine.abort_handle.borrow_mut().take();
        if let (Some(handle), Some(signal)) = (handle, engine.pipe_options.signal.as_ref()) {
            signal.RemoveAlgorithm(&handle);
        }
        let promise = engine.promise.borrow().clone();
        if let Some(promise) = promise {
            match error {
                // e. If error was given, reject promise with error.
                Some(error) => promise.Reject(i, error),
                // f. Otherwise, resolve promise with undefined.
                None => promise.Resolve(i),
            }
        }
        i.TraceNativeObject(engine.readable.clone());
        i.TraceNativeObject(engine.destination.clone());
    }

    /// PipeToEngine::ShouldWriteQueuedChunks (pipe_to_engine.cc:593-598).
    fn ShouldWriteQueuedChunks(&self) -> bool {
        self.destination.IsWritable() && !writable_stream::CloseQueuedOrInFlight(&self.destination)
    }

    /// PipeToEngine::WriteQueuedChunks (pipe_to_engine.cc:600-612): the last
    /// write's promise with any rejection ignored.
    fn WriteQueuedChunks(engine: &Rc<Self>, i: &dyn ScriptInvocation) -> Option<ScriptPromise> {
        let last_write = engine.last_write.borrow().clone();
        match last_write {
            Some(write) => ThenDerived(
                i,
                &write,
                Captures(engine),
                |i, _| Ok(i.Undefined()),
                |i, _| Ok(i.Undefined()),
            ),
            None => ToResolvedUndefinedPromise(i),
        }
    }

    /// PipeToEngine::InvokeShutdownAction: the stored action.
    fn InvokeShutdownAction(engine: &Rc<Self>, i: &dyn ScriptInvocation) -> Option<ScriptPromise> {
        match engine.shutdown_action.get()? {
            Action::AbortAlgorithm => Self::AbortAlgorithmAction(engine, i),
            // PipeToEngine::WritableStreamAbortAction (pipe_to_engine.cc:614-616).
            Action::WritableStreamAbort => {
                writable_stream::Abort(i, &engine.destination, engine.ShutdownError(i))
            }
            // PipeToEngine::ReadableStreamCancelAction (pipe_to_engine.cc:618-620).
            Action::ReadableStreamCancel => {
                readable_stream::Cancel(i, &engine.readable, engine.ShutdownError(i))
            }
            // PipeToEngine::WritableStreamDefaultWriterCloseWithErrorPropagationAction
            // (pipe_to_engine.cc:622-626).
            Action::WriterCloseWithErrorPropagation => {
                let writer = engine.Writer()?;
                WritableStreamDefaultWriter::CloseWithErrorPropagation(i, &writer)
            }
        }
    }

    fn ShutdownError(&self, i: &dyn ScriptInvocation) -> Value {
        self.shutdown_error.borrow().clone().unwrap_or_else(|| i.Undefined())
    }
}
