//! ReadableStreamBYOBReader with its ReadableStreamGenericReader members
//! (Blink core/streams/readable_stream_byob_reader.cc and
//! readable_stream_generic_reader.cc at 6c1d401f).

use super::array_buffer::ArrayBuffers;
use super::readable_byte_stream_controller::{ReadIntoRequest, ReadableByteStreamController};
use super::readable_stream::{self, ReadableStream, ReadableStreamReader, State};
use crate::script_value::{host, value};
use interaction::script::{ScriptInvocation, ScriptNativeObject, ScriptPromise, ScriptPromiseCapability, Value};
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

/// A ReadableStreamReadResult dictionary («[ "done", "value" ]»).
fn ReadResult(chunk: HostValue, done: bool) -> Value {
    value(HostValue::Record(vec![
        ("done".into(), HostValue::Boolean(done)),
        ("value".into(), chunk),
    ]))
}

/// ReadableStreamBYOBReader::BYOBReaderReadIntoRequest
/// (readable_stream_byob_reader.cc): settles read()'s promise.
struct BYOBReaderReadIntoRequest {
    resolver: ScriptPromiseCapability,
}

impl ReadIntoRequest for BYOBReaderReadIntoRequest {
    fn ChunkSteps(&self, i: &dyn ScriptInvocation, chunk: Value) {
        // 1. Resolve promise with «[ "value" → chunk, "done" → false ]».
        let _ = i.Call(&self.resolver.resolve, &i.Undefined(), &[ReadResult(host(&chunk), false)]);
    }
    fn CloseSteps(&self, i: &dyn ScriptInvocation, chunk: Value) {
        // 1. Resolve promise with «[ "value" → chunk, "done" → true ]».
        let _ = i.Call(&self.resolver.resolve, &i.Undefined(), &[ReadResult(host(&chunk), true)]);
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

/// ReadableStreamBYOBReader (readable_stream_byob_reader.h). The owner
/// stream is a weak back pointer, as in ReadableStreamDefaultReader.
pub struct ReadableStreamBYOBReader {
    owner_readable_stream: RefCell<Weak<ReadableStream>>,
    closed_resolver: RefCell<Option<ScriptPromiseCapability>>,
    pub(super) read_into_requests: RefCell<VecDeque<Rc<dyn ReadIntoRequest>>>,
}

impl ScriptNativeObject for ReadableStreamBYOBReader {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "ReadableStreamBYOBReader"
    }
    // ReadableStreamBYOBReader::Trace / ReadableStreamGenericReader::Trace.
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        if let Some(resolver) = &*self.closed_resolver.borrow() {
            visit(resolver.promise.0.clone());
            visit(resolver.resolve.clone());
            visit(resolver.reject.clone());
        }
        for request in self.read_into_requests.borrow().iter() {
            request.VisitScriptValues(visit);
        }
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Some(stream) = self.Stream() {
            visit(stream);
        }
    }
}

impl ReadableStreamBYOBReader {
    pub(super) fn new() -> Rc<Self> {
        Rc::new(Self {
            owner_readable_stream: RefCell::new(Weak::new()),
            closed_resolver: RefCell::new(None),
            read_into_requests: RefCell::new(VecDeque::new()),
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

    /// ReadableStreamGenericReader::closed.
    pub fn closed(&self) -> Option<ScriptPromise> {
        self.closed_resolver
            .borrow()
            .as_ref()
            .map(|resolver| resolver.promise.clone())
    }

    /// The `read(view, options)` method (readable_stream_byob_reader.cc
    /// read). `min` is options["min"] (1 when absent). `Err` is the
    /// exception the binding rejects with.
    pub fn read(
        i: &dyn ScriptInvocation,
        reader: &Rc<Self>,
        array_buffers: &ArrayBuffers,
        view: &Value,
        min: u64,
    ) -> Result<ScriptPromise, Value> {
        let Some(facts) = array_buffers.View(i, view)? else {
            return Err(i.TypeError(&Units(
                "Failed to execute 'read' on 'ReadableStreamBYOBReader': parameter 1 is not of type 'ArrayBufferView'.",
            )));
        };
        // 1. If view.[[ByteLength]] is 0, return a promise rejected with a
        //    TypeError exception.
        if facts.byte_length == 0 && !facts.detached {
            return Err(i.TypeError(&Units(
                "This readable stream reader cannot be used to read as the view has byte length equal to 0",
            )));
        }
        // 2. If view.[[ViewedArrayBuffer]].[[ArrayBufferByteLength]] is 0,
        //    return a promise rejected with a TypeError exception.
        if facts.buffer_byte_length == 0 && !facts.detached {
            return Err(i.TypeError(&Units(
                "This readable stream reader cannot be used to read as the viewed array buffer has 0 byte length",
            )));
        }
        // 3. If ! IsDetachedBuffer(view.[[ViewedArrayBuffer]]) is true,
        //    return a promise rejected with a TypeError exception.
        if facts.detached {
            return Err(i.TypeError(&Units(
                "This readable stream reader cannot be used to read as the viewed array buffer is detached",
            )));
        }
        // 4. If options["min"] is 0, return a promise rejected with a
        //    TypeError exception.
        if min == 0 {
            return Err(i.TypeError(&Units("options.min must be greater than 0")));
        }
        // 5. If view has a [[TypedArrayName]] internal slot,
        if facts.constructor != "DataView" {
            //  a. If options["min"] > view.[[ArrayLength]], return a promise
            //     rejected with a RangeError exception.
            if min > (facts.byte_length / facts.element_size) as u64 {
                return Err(i.RangeError(&Units(
                    "options.min must be less than or equal to view's length",
                )));
            }
        } else if min > facts.byte_length as u64 {
            // 6. Otherwise (i.e., it is a DataView), if options["min"] >
            //    view.[[ByteLength]], return a promise rejected with a
            //    RangeError exception.
            return Err(i.RangeError(&Units(
                "options.min must be less than or equal to view's byteLength",
            )));
        }
        // 7. If this.[[stream]] is undefined, return a promise rejected with a
        //    TypeError exception.
        if reader.Stream().is_none() {
            return Err(i.TypeError(&Units(
                "This readable stream reader has been released and cannot be used to read from its previous owner stream",
            )));
        }
        // 8. Let promise be a new promise.
        let resolver = i.NewPromiseCapability()?;
        // 9. Let readIntoRequest be a new read-into request.
        let read_into_request = Rc::new(BYOBReaderReadIntoRequest {
            resolver: resolver.clone(),
        });
        // 10. Perform ! ReadableStreamBYOBReaderRead(this, view,
        //     options["min"], readIntoRequest).
        Self::Read(i, reader, facts, min as usize, read_into_request);
        // 11. Return promise.
        Ok(resolver.promise)
    }

    /// ReadableStreamBYOBReaderRead (readable_stream_byob_reader.cc Read).
    pub(super) fn Read(
        i: &dyn ScriptInvocation,
        reader: &Rc<Self>,
        facts: super::array_buffer::ViewFacts,
        min: usize,
        read_into_request: Rc<dyn ReadIntoRequest>,
    ) {
        // 1. Let stream be reader.[[stream]].
        // 2. Assert: stream is not undefined.
        let Some(stream) = reader.Stream() else {
            return;
        };
        // 3. Set stream.[[disturbed]] to true.
        stream.is_disturbed.set(true);
        // 4. If stream.[[state]] is "errored", perform readIntoRequest's error
        //    steps given stream.[[storedError]].
        if stream.state.get() == State::Errored {
            read_into_request.ErrorSteps(i, stream.GetStoredError(i));
            return;
        }
        // 5. Otherwise, perform ! ReadableByteStreamControllerPullInto(
        //    stream.[[controller]], view, min, readIntoRequest).
        if let Some(controller) = stream.ByteController() {
            ReadableByteStreamController::PullInto(i, &controller, facts, min, read_into_request);
        }
    }

    /// ReadableStreamBYOBReaderErrorReadIntoRequests.
    pub(super) fn ErrorReadIntoRequests(i: &dyn ScriptInvocation, reader: &Self, e: Value) {
        // 1. Let readIntoRequests be reader.[[readIntoRequests]].
        // 2. Set reader.[[readIntoRequests]] to a new empty list.
        let requests = std::mem::take(&mut *reader.read_into_requests.borrow_mut());
        // 3. For each readIntoRequest of readIntoRequests, perform its error
        //    steps, given e.
        for request in requests {
            request.ErrorSteps(i, e.clone());
        }
    }

    /// ReadableStreamBYOBReaderRelease.
    pub fn Release(i: &dyn ScriptInvocation, reader: &Rc<Self>) {
        // 1. Perform ! ReadableStreamReaderGenericRelease(reader).
        Self::GenericRelease(i, reader);
        // 2. Let e be a new TypeError exception.
        let e = i.TypeError(&Units("Releasing BYOB reader"));
        // 3. Perform ! ReadableStreamBYOBReaderErrorReadIntoRequests(reader, e).
        Self::ErrorReadIntoRequests(i, reader, e);
    }

    /// The `releaseLock()` method.
    pub fn releaseLock(i: &dyn ScriptInvocation, reader: &Rc<Self>) {
        // 1. If this.[[stream]] is undefined, return.
        if reader.Stream().is_none() {
            return;
        }
        // 2. Perform ! ReadableStreamBYOBReaderRelease(this).
        Self::Release(i, reader);
    }

    /// SetUpReadableStreamBYOBReader (readable_stream_byob_reader.cc
    /// SetUpBYOBReader).
    pub fn SetUpBYOBReader(
        i: &dyn ScriptInvocation,
        reader: &Rc<Self>,
        stream: &Rc<ReadableStream>,
    ) -> Result<(), Value> {
        // 1. If ! IsReadableStreamLocked(stream) is true, throw a TypeError
        //    exception.
        if stream.IsLocked() {
            return Err(i.TypeError(&Units(
                "ReadableStreamBYOBReader constructor can only accept readable streams that are not yet locked to a reader",
            )));
        }
        // 2. If stream.[[controller]] does not implement
        //    ReadableByteStreamController, throw a TypeError exception.
        if stream.ByteController().is_none() {
            return Err(i.TypeError(&Units(
                "Cannot use a BYOB reader with a non-byte stream",
            )));
        }
        // 3. Perform ! ReadableStreamReaderGenericInitialize(reader, stream).
        Self::GenericInitialize(i, reader, stream);
        // 4. Set reader.[[readIntoRequests]] to a new empty list.
        Ok(())
    }

    /// The `cancel(reason)` method (ReadableStreamGenericReader).
    pub fn cancel(i: &dyn ScriptInvocation, reader: &Rc<Self>, reason: Value) -> Result<Option<ScriptPromise>, Value> {
        // 2. If this.[[stream]] is undefined, return a promise rejected with
        //    a TypeError exception.
        let Some(stream) = reader.Stream() else {
            return Err(i.TypeError(&Units(
                "This readable stream reader has been released and cannot be used to cancel its previous owner stream",
            )));
        };
        // 3. Return ! ReadableStreamReaderGenericCancel(this, reason).
        Ok(readable_stream::Cancel(i, &stream, reason))
    }

    /// ReadableStreamReaderGenericRelease (readable_stream_generic_reader.cc).
    fn GenericRelease(i: &dyn ScriptInvocation, reader: &Rc<Self>) {
        let Some(stream) = reader.Stream() else {
            return;
        };
        // 4-5. Reject (or replace with a rejected) closedPromise.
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
        // 7. Perform ! stream.[[controller]].[[ReleaseSteps]]().
        if let Some(controller) = stream.ByteController() {
            ReadableByteStreamController::ReleaseSteps(&controller);
        }
        // 8. Set stream.[[reader]] to undefined.
        *stream.reader.borrow_mut() = None;
        // 9. Set reader.[[stream]] to undefined.
        *reader.owner_readable_stream.borrow_mut() = Weak::new();
    }

    /// ReadableStreamReaderGenericInitialize (readable_stream_generic_reader.cc).
    fn GenericInitialize(i: &dyn ScriptInvocation, reader: &Rc<Self>, stream: &Rc<ReadableStream>) {
        // 1. Set reader.[[stream]] to stream.
        *reader.owner_readable_stream.borrow_mut() = Rc::downgrade(stream);
        // 2. Set stream.[[reader]] to reader.
        *stream.reader.borrow_mut() = Some(ReadableStreamReader::BYOB(reader.clone()));
        let Some(resolver) = reader.NewClosedResolver(i) else {
            return;
        };
        match stream.state.get() {
            // 3. "readable": a new promise.
            State::Readable => {}
            // 4. "closed": resolved with undefined.
            State::Closed => {
                let _ = i.Call(&resolver.resolve, &i.Undefined(), &[i.Undefined()]);
            }
            // 5. Otherwise rejected with stream.[[storedError]], handled.
            State::Errored => {
                let _ = i.Call(&resolver.reject, &i.Undefined(), &[stream.GetStoredError(i)]);
                i.MarkPromiseHandled(&resolver.promise);
            }
        }
    }
}
