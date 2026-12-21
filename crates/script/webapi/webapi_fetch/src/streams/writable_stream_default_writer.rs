//! WritableStreamDefaultWriter (Blink core/streams/
//! writable_stream_default_writer.cc / .h at 6c1d401f).

use super::miscellaneous_operations::{RejectedPromise, ToResolvedUndefinedPromise};
use super::stream_promise::StreamPromiseResolver;
use super::writable_stream::{
    self, CloseQueuedOrInFlight, CreateCannotActionOnStateStreamException,
    CreateCannotActionOnStateStreamMessage, Units, WritableState, WritableStream,
};
use super::writable_stream_default_controller::WritableStreamDefaultController;
use interaction::script::{ScriptInvocation, ScriptNativeObject, ScriptPromise, Value};
use std::{
    any::Any,
    cell::RefCell,
    rc::{Rc, Weak},
};

/// CreateWriterLockReleasedMessage (writable_stream_default_writer.cc).
pub(super) fn CreateWriterLockReleasedMessage(verbed: &str) -> String {
    format!("This writable stream writer has been released and cannot be {verbed}")
}

/// WritableStreamDefaultWriter (writable_stream_default_writer.h). The
/// owner stream is a weak back pointer (the stream owns its writer); the
/// writer's Trace edge keeps the stream alive while the writer is.
pub struct WritableStreamDefaultWriter {
    owner_writable_stream: RefCell<Weak<WritableStream>>,
    closed_resolver: RefCell<Rc<StreamPromiseResolver>>,
    ready_resolver: RefCell<Rc<StreamPromiseResolver>>,
}

impl ScriptNativeObject for WritableStreamDefaultWriter {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "WritableStreamDefaultWriter"
    }
    // WritableStreamDefaultWriter::Trace
    // (writable_stream_default_writer.cc:507-512).
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        self.closed_resolver.borrow().VisitScriptValues(visit);
        self.ready_resolver.borrow().VisitScriptValues(visit);
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Some(stream) = self.OwnerWritableStream() {
            visit(stream);
        }
    }
}

impl WritableStreamDefaultWriter {
    /// WritableStreamDefaultWriter::WritableStreamDefaultWriter
    /// (writable_stream_default_writer.cc:56-158): SetUpWritableStreamDefaultWriter.
    pub fn Create(i: &dyn ScriptInvocation, stream: &Rc<WritableStream>) -> Result<Rc<Self>, Value> {
        // 2. If ! IsWritableStreamLocked(stream) is true, throw a TypeError
        //    exception.
        if stream.IsLocked() {
            return Err(i.TypeError(&Units("Cannot create writer when WritableStream is locked")));
        }
        let closed_resolver = StreamPromiseResolver::Create(i).ok_or_else(|| i.Undefined())?;
        let ready_resolver = StreamPromiseResolver::Create(i).ok_or_else(|| i.Undefined())?;
        // 3. Set writer.[[ownerWritableStream]] to stream.
        let writer = Rc::new(Self {
            owner_writable_stream: RefCell::new(Rc::downgrade(stream)),
            closed_resolver: RefCell::new(closed_resolver.clone()),
            ready_resolver: RefCell::new(ready_resolver.clone()),
        });
        // 4. Set stream.[[writer]] to writer.
        stream.SetWriter(Some(writer.clone()));
        // 5. Let state be stream.[[state]].
        match stream.GetState() {
            // 6. If state is "writable",
            WritableState::Writable => {
                // a. If ! WritableStreamCloseQueuedOrInFlight(stream) is false
                //    and stream.[[backpressure]] is true, set
                //    writer.[[readyPromise]] to a new promise (done above).
                // b. Otherwise, set writer.[[readyPromise]] to a promise
                //    resolved with undefined.
                if CloseQueuedOrInFlight(stream) || !stream.HasBackpressure() {
                    ready_resolver.Resolve(i);
                }
                // c. Set writer.[[closedPromise]] to a new promise.
            }
            // 7. Otherwise, if state is "erroring",
            WritableState::Erroring => {
                // a. Set writer.[[readyPromise]] to a promise rejected with
                //    stream.[[storedError]], marked handled.
                ready_resolver.RejectHandled(i, stream.GetStoredError(i));
                // c. Set writer.[[closedPromise]] to a new promise.
            }
            // 8. Otherwise, if state is "closed",
            WritableState::Closed => {
                // a-b. Both promises resolved with undefined.
                ready_resolver.Resolve(i);
                closed_resolver.Resolve(i);
            }
            // 9. Otherwise, state is "errored",
            WritableState::Errored => {
                // b-e. Both promises rejected with storedError, handled.
                let stored_error = stream.GetStoredError(i);
                ready_resolver.RejectHandled(i, stored_error.clone());
                closed_resolver.RejectHandled(i, stored_error);
            }
        }
        Ok(writer)
    }

    /// writer.[[ownerWritableStream]] (undefined once released).
    pub fn OwnerWritableStream(&self) -> Option<Rc<WritableStream>> {
        self.owner_writable_stream.borrow().upgrade()
    }
    pub(super) fn ClosedResolver(&self) -> Rc<StreamPromiseResolver> {
        self.closed_resolver.borrow().clone()
    }
    pub(super) fn ReadyResolver(&self) -> Rc<StreamPromiseResolver> {
        self.ready_resolver.borrow().clone()
    }

    /// The `closed` attribute (writable_stream_default_writer.cc:160-165).
    pub fn closed(&self) -> ScriptPromise {
        self.closed_resolver.borrow().Promise()
    }
    /// The `ready` attribute (writable_stream_default_writer.cc:184-189).
    pub fn ready(&self) -> ScriptPromise {
        self.ready_resolver.borrow().Promise()
    }

    /// The `desiredSize` attribute (writable_stream_default_writer.cc:
    /// 167-182): `Err` is the TypeError for a released writer; `Ok(None)`
    /// is null.
    pub fn desiredSize(&self, i: &dyn ScriptInvocation) -> Result<Option<f64>, Value> {
        // 1. If this.[[ownerWritableStream]] is undefined, throw a TypeError
        //    exception.
        if self.OwnerWritableStream().is_none() {
            return Err(i.TypeError(&Units(&CreateWriterLockReleasedMessage(
                "used to get the desiredSize",
            ))));
        }
        // 2. Return ! WritableStreamDefaultWriterGetDesiredSize(this).
        Ok(self.GetDesiredSizeInternal())
    }

    /// The `abort(reason)` method (writable_stream_default_writer.cc:200-216).
    pub fn abort(i: &dyn ScriptInvocation, writer: &Rc<Self>, reason: Value) -> Result<Option<ScriptPromise>, Value> {
        // 2. If this.[[ownerWritableStream]] is undefined, return a promise
        //    rejected with a TypeError exception.
        let Some(stream) = writer.OwnerWritableStream() else {
            return Err(i.TypeError(&Units(&CreateWriterLockReleasedMessage("aborted"))));
        };
        // 3. Return ! WritableStreamDefaultWriterAbort(this, reason).
        Ok(writable_stream::Abort(i, &stream, reason))
    }

    /// The `close()` method (writable_stream_default_writer.cc:218-244).
    pub fn close(i: &dyn ScriptInvocation, writer: &Rc<Self>) -> Result<Option<ScriptPromise>, Value> {
        // 2. Let stream be this.[[ownerWritableStream]].
        // 3. If stream is undefined, return a promise rejected with a
        //    TypeError exception.
        let Some(stream) = writer.OwnerWritableStream() else {
            return Err(i.TypeError(&Units(&CreateWriterLockReleasedMessage("closed"))));
        };
        // 4. If ! WritableStreamCloseQueuedOrInFlight(stream) is true, return
        //    a promise rejected with a TypeError exception.
        if CloseQueuedOrInFlight(&stream) {
            return Err(i.TypeError(&Units(
                "Cannot close a writable stream that has already been requested to be closed",
            )));
        }
        // 5. Return ! WritableStreamDefaultWriterClose(this).
        Ok(Self::Close(i, writer))
    }

    /// The `releaseLock()` method (writable_stream_default_writer.cc:246-261).
    pub fn releaseLock(i: &dyn ScriptInvocation, writer: &Rc<Self>) {
        // 2. If stream is undefined, return.
        if writer.OwnerWritableStream().is_none() {
            return;
        }
        // 4. Perform ! WritableStreamDefaultWriterRelease(this).
        Self::Release(i, writer);
    }

    /// The `write(chunk)` method (writable_stream_default_writer.cc:272-294).
    pub fn write(i: &dyn ScriptInvocation, writer: &Rc<Self>, chunk: Value) -> Result<Option<ScriptPromise>, Value> {
        // 2. If this.[[ownerWritableStream]] is undefined, return a promise
        //    rejected with a TypeError exception.
        if writer.OwnerWritableStream().is_none() {
            return Err(i.TypeError(&Units(&CreateWriterLockReleasedMessage("written to"))));
        }
        if !i.ContextIsValid() {
            return Err(i.TypeError(&Units("invalid realm")));
        }
        // 3. Return ! WritableStreamDefaultWriterWrite(this, chunk).
        Ok(Self::Write(i, writer, chunk))
    }

    /// WritableStreamDefaultWriterEnsureReadyPromiseRejected
    /// (writable_stream_default_writer.cc:296-319).
    pub(super) fn EnsureReadyPromiseRejected(i: &dyn ScriptInvocation, writer: &Self, error: Value) {
        if !i.ContextIsValid() {
            return;
        }
        // 1. If writer.[[readyPromise]].[[PromiseState]] is "pending", reject
        //    writer.[[readyPromise]] with error.
        // 2. Otherwise, set writer.[[readyPromise]] to a promise rejected
        //    with error.
        if writer.ready_resolver.borrow().IsSettled() {
            let Some(resolver) = StreamPromiseResolver::Create(i) else {
                return;
            };
            *writer.ready_resolver.borrow_mut() = resolver;
        }
        // 3. Set writer.[[readyPromise]].[[PromiseIsHandled]] to true.
        writer.ReadyResolver().RejectHandled(i, error);
    }

    /// WritableStreamDefaultWriterEnsureClosedPromiseRejected
    /// (writable_stream_default_writer.cc:547-570).
    fn EnsureClosedPromiseRejected(i: &dyn ScriptInvocation, writer: &Self, error: Value) {
        if !i.ContextIsValid() {
            return;
        }
        if writer.closed_resolver.borrow().IsSettled() {
            let Some(resolver) = StreamPromiseResolver::Create(i) else {
                return;
            };
            *writer.closed_resolver.borrow_mut() = resolver;
        }
        writer.ClosedResolver().RejectHandled(i, error);
    }

    /// WritableStreamDefaultWriterCloseWithErrorPropagation
    /// (writable_stream_default_writer.cc:321-354).
    pub(super) fn CloseWithErrorPropagation(i: &dyn ScriptInvocation, writer: &Rc<Self>) -> Option<ScriptPromise> {
        // 1. Let stream be writer.[[ownerWritableStream]].
        let stream = writer.OwnerWritableStream()?;
        // 3. Let state be stream.[[state]].
        let state = stream.GetState();
        // 4. If ! WritableStreamCloseQueuedOrInFlight(stream) is true or state
        //    is "closed", return a promise resolved with undefined.
        if CloseQueuedOrInFlight(&stream) || state == WritableState::Closed {
            return ToResolvedUndefinedPromise(i);
        }
        // 5. If state is "errored", return a promise rejected with
        //    stream.[[storedError]].
        if state == WritableState::Errored {
            return RejectedPromise(i, stream.GetStoredError(i));
        }
        // 7. Return ! WritableStreamDefaultWriterClose(writer).
        Self::Close(i, writer)
    }

    /// WritableStreamDefaultWriterRelease (writable_stream_default_writer.cc:
    /// 356-388).
    pub fn Release(i: &dyn ScriptInvocation, writer: &Rc<Self>) {
        // 1. Let stream be writer.[[ownerWritableStream]].
        let Some(stream) = writer.OwnerWritableStream() else {
            return;
        };
        // 4. Let releasedError be a new TypeError.
        let released_error = i.TypeError(&Units(
            "This writable stream writer has been released and cannot be used to monitor the stream's state",
        ));
        // 5. Perform ! WritableStreamDefaultWriterEnsureReadyPromiseRejected(
        //    writer, releasedError).
        Self::EnsureReadyPromiseRejected(i, writer, released_error.clone());
        // 6. Perform ! WritableStreamDefaultWriterEnsureClosedPromiseRejected(
        //    writer, releasedError).
        Self::EnsureClosedPromiseRejected(i, writer, released_error);
        // 7. Set stream.[[writer]] to undefined.
        stream.SetWriter(None);
        // 8. Set writer.[[ownerWritableStream]] to undefined.
        *writer.owner_writable_stream.borrow_mut() = Weak::new();
        i.TraceNativeObject(stream);
    }

    /// WritableStreamDefaultWriterWrite (writable_stream_default_writer.cc:
    /// 390-471). `None` only when the realm cannot create a promise.
    pub(super) fn Write(i: &dyn ScriptInvocation, writer: &Rc<Self>, chunk: Value) -> Option<ScriptPromise> {
        // 1. Let stream be writer.[[ownerWritableStream]].
        let stream = writer.OwnerWritableStream()?;
        // 3. Let controller be stream.[[writableStreamController]].
        let controller = stream.Controller()?;
        // 4. Let chunkSize be ! WritableStreamDefaultControllerGetChunkSize(
        //    controller, chunk).
        let chunk_size = WritableStreamDefaultController::GetChunkSize(i, &controller, &chunk);
        let resolver = StreamPromiseResolver::Create(i)?;
        // 5. If stream is not equal to writer.[[ownerWritableStream]], return
        //    a promise rejected with a TypeError exception.
        if !writer.OwnerWritableStream().is_some_and(|owner| Rc::ptr_eq(&owner, &stream)) {
            resolver.Reject(i, i.TypeError(&Units(&CreateWriterLockReleasedMessage("written to"))));
            return Some(resolver.Promise());
        }
        // 6. Let state be stream.[[state]].
        let state = stream.GetState();
        // 7. If state is "errored", return a promise rejected with
        //    stream.[[storedError]].
        if state == WritableState::Errored {
            resolver.Reject(i, stream.GetStoredError(i));
            return Some(resolver.Promise());
        }
        // 8. If ! WritableStreamCloseQueuedOrInFlight(stream) is true or state
        //    is "closed", return a promise rejected with a TypeError exception
        //    indicating that the stream is closing or closed.
        if CloseQueuedOrInFlight(&stream) {
            resolver.Reject(i, i.TypeError(&CreateCannotActionOnStateStreamMessage("write to", "closing")));
            return Some(resolver.Promise());
        }
        if state == WritableState::Closed {
            resolver.Reject(i, CreateCannotActionOnStateStreamException(i, "write to", WritableState::Closed));
            return Some(resolver.Promise());
        }
        // 9. If state is "erroring", return a promise rejected with
        //    stream.[[storedError]].
        if state == WritableState::Erroring {
            resolver.Reject(i, stream.GetStoredError(i));
            return Some(resolver.Promise());
        }
        // 10. Assert: state is "writable".
        // 11. Let promise be ! WritableStreamAddWriteRequest(stream).
        writable_stream::AddWriteRequest(&stream, resolver.clone());
        // 12. Perform ! WritableStreamDefaultControllerWrite(controller,
        //     chunk, chunkSize).
        WritableStreamDefaultController::Write(i, &controller, chunk, chunk_size);
        // 13. Return promise.
        Some(resolver.Promise())
    }

    /// WritableStreamDefaultWriterGetDesiredSize
    /// (writable_stream_default_writer.cc:473-498).
    pub fn GetDesiredSizeInternal(&self) -> Option<f64> {
        let stream = self.OwnerWritableStream()?;
        match stream.GetState() {
            // 3. If state is "errored" or "erroring", return null.
            WritableState::Errored | WritableState::Erroring => None,
            // 4. If state is "closed", return 0.
            WritableState::Closed => Some(0.0),
            // 5. Return ! WritableStreamDefaultControllerGetDesiredSize(
            //    stream.[[writableStreamController]]).
            WritableState::Writable => stream.Controller().map(|controller| controller.GetDesiredSize()),
        }
    }

    /// WritableStreamDefaultWriter::ResetReadyPromise
    /// (writable_stream_default_writer.cc:500-505).
    pub(super) fn ResetReadyPromise(&self, i: &dyn ScriptInvocation) {
        if let Some(resolver) = StreamPromiseResolver::Create(i) {
            *self.ready_resolver.borrow_mut() = resolver;
        }
    }

    /// WritableStreamDefaultWriterClose (writable_stream_default_writer.cc:
    /// 532-545).
    pub(super) fn Close(i: &dyn ScriptInvocation, writer: &Rc<Self>) -> Option<ScriptPromise> {
        // 1. Let stream be writer.[[ownerWritableStream]].
        let stream = writer.OwnerWritableStream()?;
        // 3. Return ! WritableStreamClose(stream).
        writable_stream::Close(i, &stream)
    }
}
