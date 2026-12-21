//! ReadableStreamDefaultReader and the ReadableStreamGenericReader mixin
//! (Blink core/streams/readable_stream_default_reader.cc,
//! readable_stream_generic_reader.cc and read_request.h at 6c1d401f).

use super::readable_byte_stream_controller::ReadableByteStreamController;
use super::readable_stream::{self, ReadableStream, ReadableStreamController, ReadableStreamReader, State};
use super::readable_stream_default_controller::ReadableStreamDefaultController;
use crate::script_value::value;
use interaction::script::{
    ScriptInvocation, ScriptNativeObject, ScriptPromise, ScriptPromiseCapability, Value,
};
use javascript::javascript_runtime::HostValue;
use std::{
    any::Any,
    cell::RefCell,
    collections::VecDeque,
    rc::{Rc, Weak},
};

fn Units(message: &str) -> Vec<u16> {
    message.encode_utf16().collect()
}

/// ReadRequest (read_request.h): the steps a read performs once a chunk,
/// the end of the stream or an error is available.
// Kept: ReadRequest, a Blink virtual class (DefaultReaderReadRequest here;
// Blink's IterationReadRequest, TeeEngine and PipeToEngine requests are not
// translated yet).
pub trait ReadRequest {
    fn ChunkSteps(&self, i: &dyn ScriptInvocation, chunk: Value);
    fn CloseSteps(&self, i: &dyn ScriptInvocation);
    fn ErrorSteps(&self, i: &dyn ScriptInvocation, e: Value);
    /// ReadRequest::Trace.
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value));
}

/// A ReadableStreamReadResult dictionary (readable_stream_read_result.idl)
/// as Blink's dictionary conversion creates it: its members in sorted
/// order ("done", then "value").
fn ReadResult(chunk: HostValue, done: bool) -> Value {
    value(HostValue::Record(vec![
        ("done".into(), HostValue::Boolean(done)),
        ("value".into(), chunk),
    ]))
}

/// ReadableStreamDefaultReader::DefaultReaderReadRequest
/// (readable_stream_default_reader.cc:19-54): settles read()'s promise.
struct DefaultReaderReadRequest {
    resolver: ScriptPromiseCapability,
}

impl ReadRequest for DefaultReaderReadRequest {
    fn ChunkSteps(&self, i: &dyn ScriptInvocation, chunk: Value) {
        // 1. Resolve promise with «[ "value" → chunk, "done" → false ]».
        let chunk = crate::script_value::host(&chunk);
        let _ = i.Call(&self.resolver.resolve, &i.Undefined(), &[ReadResult(chunk, false)]);
    }
    fn CloseSteps(&self, i: &dyn ScriptInvocation) {
        // 1. Resolve promise with «[ "value" → undefined, "done" → true ]».
        let _ = i.Call(
            &self.resolver.resolve,
            &i.Undefined(),
            &[ReadResult(HostValue::default(), true)],
        );
    }
    fn ErrorSteps(&self, i: &dyn ScriptInvocation, e: Value) {
        // 1. Reject promise with e.
        let _ = i.Call(&self.resolver.reject, &i.Undefined(), &[e]);
    }
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        visit(self.resolver.promise.0.clone());
        visit(self.resolver.resolve.clone());
        visit(self.resolver.reject.clone());
    }
}

/// ReadableStreamDefaultReader (readable_stream_default_reader.h) with its
/// ReadableStreamGenericReader members. The owner stream is a weak back
/// pointer (the stream owns its reader); the reader's Trace edge to the
/// stream keeps the stream alive while the reader is.
pub struct ReadableStreamDefaultReader {
    owner_readable_stream: RefCell<Weak<ReadableStream>>,
    closed_resolver: RefCell<Option<ScriptPromiseCapability>>,
    pub(super) read_requests: RefCell<VecDeque<Rc<dyn ReadRequest>>>,
}

impl ScriptNativeObject for ReadableStreamDefaultReader {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "ReadableStreamDefaultReader"
    }
    // ReadableStreamDefaultReader::Trace / ReadableStreamGenericReader::Trace
    // (readable_stream_default_reader.cc:229-233,
    // readable_stream_generic_reader.cc:97-101).
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        if let Some(resolver) = &*self.closed_resolver.borrow() {
            visit(resolver.promise.0.clone());
            visit(resolver.resolve.clone());
            visit(resolver.reject.clone());
        }
        for request in self.read_requests.borrow().iter() {
            request.VisitScriptValues(visit);
        }
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Some(stream) = self.Stream() {
            visit(stream);
        }
    }
}

impl ReadableStreamDefaultReader {
    pub(super) fn new() -> Rc<Self> {
        Rc::new(Self {
            owner_readable_stream: RefCell::new(Weak::new()),
            closed_resolver: RefCell::new(None),
            read_requests: RefCell::new(VecDeque::new()),
        })
    }

    /// reader.[[stream]] (undefined once released).
    pub fn Stream(&self) -> Option<Rc<ReadableStream>> {
        self.owner_readable_stream.borrow().upgrade()
    }

    fn NewClosedResolver(&self, i: &dyn ScriptInvocation) -> Option<ScriptPromiseCapability> {
        let resolver = i.NewPromiseCapability().ok()?;
        *self.closed_resolver.borrow_mut() = Some(resolver.clone());
        Some(resolver)
    }

    /// ClosedResolver()->Resolve().
    pub(super) fn ResolveClosed(&self, i: &dyn ScriptInvocation) {
        let resolver = self.closed_resolver.borrow().clone();
        if let Some(resolver) = resolver {
            let _ = i.Call(&resolver.resolve, &i.Undefined(), &[i.Undefined()]);
        }
    }

    /// ClosedResolver()->Reject(e), then closed().MarkAsHandled().
    pub(super) fn RejectClosed(&self, i: &dyn ScriptInvocation, e: Value) {
        let resolver = self.closed_resolver.borrow().clone();
        if let Some(resolver) = resolver {
            let _ = i.Call(&resolver.reject, &i.Undefined(), &[e]);
            i.MarkPromiseHandled(&resolver.promise);
        }
    }

    /// ReadableStreamGenericReader::closed (readable_stream_generic_reader.cc:
    /// 21-26): this.[[closedPromise]].
    pub fn closed(&self) -> Option<ScriptPromise> {
        self.closed_resolver
            .borrow()
            .as_ref()
            .map(|resolver| resolver.promise.clone())
    }

    /// ReadableStreamDefaultReader::read (readable_stream_default_reader.cc:
    /// 82-121). `Err` is the TypeError the binding rejects with.
    pub fn read(i: &dyn ScriptInvocation, reader: &Rc<Self>) -> Result<ScriptPromise, Value> {
        // 1. If this.[[stream]] is undefined, return a promise rejected with a
        //    TypeError exception.
        if reader.Stream().is_none() {
            return Err(i.TypeError(&Units(
                "This readable stream reader has been released and cannot be used to read from its previous owner stream",
            )));
        }
        if !i.ContextIsValid() {
            return Err(i.TypeError(&Units("Context is detached")));
        }

        // 2. Let promise be a new promise.
        let resolver = i.NewPromiseCapability()?;

        // 3. Let readRequest be a new read request (DefaultReaderReadRequest).
        let read_request = Rc::new(DefaultReaderReadRequest {
            resolver: resolver.clone(),
        });

        // 4. Perform ! ReadableStreamReaderRead(this).
        Self::Read(i, reader, read_request);

        // 5. Return promise.
        Ok(resolver.promise)
    }

    /// ReadableStreamDefaultReaderRead (readable_stream_default_reader.cc:
    /// 123-162).
    pub fn Read(i: &dyn ScriptInvocation, reader: &Rc<Self>, read_request: Rc<dyn ReadRequest>) {
        // 1. Let stream be reader.[[stream]].
        // 2. Assert: stream is not undefined.
        let Some(stream) = reader.Stream() else {
            return;
        };

        // 3. Set stream.[[disturbed]] to true.
        stream.is_disturbed.set(true);

        match stream.state.get() {
            // 4. If stream.[[state]] is "closed", perform readRequest's close
            //    steps.
            State::Closed => read_request.CloseSteps(i),
            // 5. Otherwise, if stream.[[state]] is "errored", perform
            //    readRequest's error steps given stream.[[storedError]].
            State::Errored => read_request.ErrorSteps(i, stream.GetStoredError(i)),
            // 6. Otherwise,
            //   2. Perform ! stream.[[controller]].[[PullSteps]](readRequest).
            State::Readable => match stream.ControllerVariant() {
                Some(ReadableStreamController::Default(controller)) => {
                    ReadableStreamDefaultController::PullSteps(i, &controller, read_request);
                }
                Some(ReadableStreamController::Byte(controller)) => {
                    ReadableByteStreamController::PullSteps(i, &controller, read_request);
                }
                None => {}
            },
        }
    }

    /// ReadableStreamDefaultReaderErrorReadRequests
    /// (readable_stream_default_reader.cc:164-178).
    pub(super) fn ErrorReadRequests(i: &dyn ScriptInvocation, reader: &Self, e: Value) {
        // 1. Let readRequests be reader.[[readRequests]].
        // 2. Set reader.[[readRequests]] to a new empty list.
        let read_requests = std::mem::take(&mut *reader.read_requests.borrow_mut());
        // 3. For each readRequest of readRequests,
        for read_request in read_requests {
            //   a. Perform readRequest's error steps, given e.
            read_request.ErrorSteps(i, e.clone());
        }
    }

    /// ReadableStreamDefaultReaderRelease (readable_stream_default_reader.cc:
    /// 180-192).
    pub fn Release(i: &dyn ScriptInvocation, reader: &Rc<Self>) {
        // 1. Perform ! ReadableStreamReaderGenericRelease(reader).
        Self::GenericRelease(i, reader);

        // 2. Let e be a new TypeError exception.
        let e = i.TypeError(&Units("Releasing Default reader"));

        // 3. Perform ! ReadableStreamDefaultReaderErrorReadRequests(reader, e).
        Self::ErrorReadRequests(i, reader, e);
    }

    /// The `releaseLock()` method (readable_stream_default_reader.cc:194-204).
    pub fn releaseLock(i: &dyn ScriptInvocation, reader: &Rc<Self>) {
        // 1. If this.[[stream]] is undefined, return.
        if reader.Stream().is_none() {
            return;
        }
        // 2. Perform ! ReadableStreamDefaultReaderRelease(this).
        Self::Release(i, reader);
    }

    /// SetUpReadableStreamDefaultReader (readable_stream_default_reader.cc:
    /// 206-227).
    pub fn SetUpDefaultReader(
        i: &dyn ScriptInvocation,
        reader: &Rc<Self>,
        stream: &Rc<ReadableStream>,
    ) -> Result<(), Value> {
        // 1. If ! IsReadableStreamLocked(stream) is true, throw a TypeError
        //    exception.
        if stream.IsLocked() {
            return Err(i.TypeError(&Units(
                "ReadableStreamDefaultReader constructor can only accept readable streams that are not yet locked to a reader",
            )));
        }

        // 2. Perform ! ReadableStreamReaderGenericInitialize(reader, stream).
        Self::GenericInitialize(i, reader, stream);

        // 3. Set reader.[[readRequests]] to a new empty List.
        debug_assert!(reader.read_requests.borrow().is_empty());
        Ok(())
    }

    /// The `cancel(reason)` method (readable_stream_generic_reader.cc:37-53).
    pub fn cancel(i: &dyn ScriptInvocation, reader: &Rc<Self>, reason: Value) -> Result<Option<ScriptPromise>, Value> {
        // 2. If this.[[ownerReadableStream]] is undefined, return a promise
        //    rejected with a TypeError exception.
        let Some(stream) = reader.Stream() else {
            return Err(i.TypeError(&Units(
                "This readable stream reader has been released and cannot be used to cancel its previous owner stream",
            )));
        };
        // 3. Return ! ReadableStreamReaderGenericCancel(this, reason)
        //    (GenericCancel, readable_stream_generic_reader.cc:103-116).
        Ok(readable_stream::Cancel(i, &stream, reason))
    }

    /// ReadableStreamReaderGenericRelease (readable_stream_generic_reader.cc:
    /// 55-95).
    pub(super) fn GenericRelease(i: &dyn ScriptInvocation, reader: &Rc<Self>) {
        // 1. Let stream be reader.[[stream]].
        // 2. Assert: stream is not undefined.
        let Some(stream) = reader.Stream() else {
            return;
        };

        // 4. If stream.[[state]] is "readable", reject reader.[[closedPromise]]
        //    with a TypeError exception.
        // 5. Otherwise, set reader.[[closedPromise]] to a promise rejected
        //    with a TypeError exception.
        let resolver = if stream.state.get() != State::Readable {
            reader.NewClosedResolver(i)
        } else {
            reader.closed_resolver.borrow().clone()
        };
        if let Some(resolver) = resolver {
            let e = i.TypeError(&Units(
                "This readable stream reader has been released and cannot be used to monitor the stream's state",
            ));
            let _ = i.Call(&resolver.reject, &i.Undefined(), &[e]);
            // 6. Set reader.[[closedPromise]].[[PromiseIsHandled]] to true.
            i.MarkPromiseHandled(&resolver.promise);
        }

        // 7. Perform ! stream.[[controller]].[[ReleaseSteps]]() (the default
        //    controller's ReleaseSteps return).
        if let Some(controller) = stream.ByteController() {
            ReadableByteStreamController::ReleaseSteps(&controller);
        }

        // 8. Set stream.[[reader]] to undefined.
        *stream.reader.borrow_mut() = None;

        // 9. Set reader.[[stream]] to undefined.
        *reader.owner_readable_stream.borrow_mut() = Weak::new();
    }

    /// ReadableStreamReaderGenericInitialize
    /// (readable_stream_generic_reader.cc:118-163).
    fn GenericInitialize(i: &dyn ScriptInvocation, reader: &Rc<Self>, stream: &Rc<ReadableStream>) {
        // 1. Set reader.[[ownerReadableStream]] to stream.
        *reader.owner_readable_stream.borrow_mut() = Rc::downgrade(stream);

        // 2. Set stream.[[reader]] to reader.
        *stream.reader.borrow_mut() = Some(ReadableStreamReader::Default(reader.clone()));
        let Some(resolver) = reader.NewClosedResolver(i) else {
            return;
        };

        match stream.state.get() {
            // 3. If stream.[[state]] is "readable",
            //   a. Set reader.[[closedPromise]] to a new promise.
            State::Readable => {}
            // 4. Otherwise, if stream.[[state]] is "closed",
            //   a. Set reader.[[closedPromise]] to a promise resolved with
            //      undefined.
            State::Closed => {
                let _ = i.Call(&resolver.resolve, &i.Undefined(), &[i.Undefined()]);
            }
            // 5. Otherwise,
            State::Errored => {
                // b. Set reader.[[closedPromise]] to a promise rejected with
                //    stream.[[storedError]].
                let _ = i.Call(&resolver.reject, &i.Undefined(), &[stream.GetStoredError(i)]);
                // c. Set reader.[[closedPromise]].[[PromiseIsHandled]] to true.
                i.MarkPromiseHandled(&resolver.promise);
            }
        }
    }
}
