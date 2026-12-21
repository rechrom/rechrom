//! WritableStream (Blink core/streams/writable_stream.cc / .h at 6c1d401f):
//! the stream's state machine and the abstract operations its controller
//! and writer call.
//!
//! As for ReadableStream, every algorithm runs in the Window's ScriptState
//! invocation (`i`); the stream, its default controller and its default
//! writer are native objects of the Window's wrapper store whose retained
//! script values (stored error, request promises, the pending abort
//! request) are published by their Trace after each change.

use super::miscellaneous_operations::{
    StrategySizeAlgorithm, StrategyUnpacker, StreamAlgorithm, StreamStartAlgorithm,
    ScriptValueToObject, RejectedPromise, ToResolvedUndefinedPromise,
};
use super::stream_promise::{StreamPromiseResolver, Then};
use super::writable_stream_default_controller::WritableStreamDefaultController;
use super::writable_stream_default_writer::WritableStreamDefaultWriter;
use interaction::abort::AbortController;
use interaction::script::{ScriptInvocation, ScriptNativeObject, ScriptPromise, Value};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
};

pub(super) fn Units(message: &str) -> Vec<u16> {
    message.encode_utf16().collect()
}

/// WritableStream::State (writable_stream.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WritableState {
    Writable,
    Closed,
    Erroring,
    Errored,
}

/// WritableStream::PendingAbortRequest (writable_stream.cc:39-68).
pub(super) struct PendingAbortRequest {
    resolver: Rc<StreamPromiseResolver>,
    reason: Value,
    was_already_erroring: bool,
}

/// WritableStream (writable_stream.h).
pub struct WritableStream {
    pub(super) state: Cell<WritableState>,
    pub(super) has_backpressure: Cell<bool>,
    close_request: RefCell<Option<Rc<StreamPromiseResolver>>>,
    in_flight_write_request: RefCell<Option<Rc<StreamPromiseResolver>>>,
    in_flight_close_request: RefCell<Option<Rc<StreamPromiseResolver>>>,
    pending_abort_request: RefCell<Option<PendingAbortRequest>>,
    stored_error: RefCell<Option<Value>>,
    writable_stream_controller: RefCell<Option<Rc<WritableStreamDefaultController>>>,
    writer: RefCell<Option<Rc<WritableStreamDefaultWriter>>>,
    write_requests: RefCell<VecDeque<Rc<StreamPromiseResolver>>>,
}

impl ScriptNativeObject for WritableStream {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "WritableStream"
    }
    // WritableStream::Trace (writable_stream.cc:914-924).
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        for request in [
            &self.close_request,
            &self.in_flight_write_request,
            &self.in_flight_close_request,
        ] {
            if let Some(resolver) = &*request.borrow() {
                resolver.VisitScriptValues(visit);
            }
        }
        if let Some(request) = &*self.pending_abort_request.borrow() {
            request.resolver.VisitScriptValues(visit);
            visit(request.reason.clone());
        }
        if let Some(error) = self.stored_error.borrow().clone() {
            visit(error);
        }
        for request in self.write_requests.borrow().iter() {
            request.VisitScriptValues(visit);
        }
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Some(controller) = self.writable_stream_controller.borrow().clone() {
            visit(controller);
        }
        if let Some(writer) = self.writer.borrow().clone() {
            visit(writer);
        }
    }
}

impl WritableStream {
    /// WritableStream::WritableStream: state "writable", no backpressure.
    pub(super) fn new() -> Rc<Self> {
        Rc::new(Self {
            state: Cell::new(WritableState::Writable),
            has_backpressure: Cell::new(false),
            close_request: RefCell::new(None),
            in_flight_write_request: RefCell::new(None),
            in_flight_close_request: RefCell::new(None),
            pending_abort_request: RefCell::new(None),
            stored_error: RefCell::new(None),
            writable_stream_controller: RefCell::new(None),
            writer: RefCell::new(None),
            write_requests: RefCell::new(VecDeque::new()),
        })
    }

    pub fn GetState(&self) -> WritableState {
        self.state.get()
    }
    /// IsWritableStreamLocked (writable_stream.h).
    pub fn IsLocked(&self) -> bool {
        self.writer.borrow().is_some()
    }
    pub fn IsWritable(&self) -> bool {
        self.state.get() == WritableState::Writable
    }
    pub fn IsErroring(&self) -> bool {
        self.state.get() == WritableState::Erroring
    }
    pub fn IsErrored(&self) -> bool {
        self.state.get() == WritableState::Errored
    }
    /// WritableStream::IsClosingOrClosed (writable_stream.h).
    pub fn IsClosingOrClosed(&self) -> bool {
        CloseQueuedOrInFlight(self) || self.state.get() == WritableState::Closed
    }
    pub fn HasBackpressure(&self) -> bool {
        self.has_backpressure.get()
    }
    pub(super) fn HasInFlightWriteRequest(&self) -> bool {
        self.in_flight_write_request.borrow().is_some()
    }
    pub(super) fn Controller(&self) -> Option<Rc<WritableStreamDefaultController>> {
        self.writable_stream_controller.borrow().clone()
    }
    pub(super) fn Writer(&self) -> Option<Rc<WritableStreamDefaultWriter>> {
        self.writer.borrow().clone()
    }
    pub(super) fn SetController(&self, controller: Option<Rc<WritableStreamDefaultController>>) {
        *self.writable_stream_controller.borrow_mut() = controller;
    }
    pub(super) fn SetWriter(&self, writer: Option<Rc<WritableStreamDefaultWriter>>) {
        *self.writer.borrow_mut() = writer;
    }
    /// WritableStream::GetStoredError (writable_stream.cc:858-861).
    pub(super) fn GetStoredError(&self, i: &dyn ScriptInvocation) -> Value {
        self.stored_error.borrow().clone().unwrap_or_else(|| i.Undefined())
    }
}

/// WritableStream::Create from JavaScript (`new WritableStream(underlyingSink,
/// strategy)`) and InitInternal (writable_stream.cc:928-991). `abort` is
/// the controller's AbortController, created over the Window's store.
pub fn Create(
    i: &dyn ScriptInvocation,
    raw_underlying_sink: Value,
    raw_strategy: Value,
    abort: Rc<AbortController>,
) -> Result<Rc<WritableStream>, Value> {
    let stream = WritableStream::new();
    let underlying_sink = ScriptValueToObject(i, raw_underlying_sink)?;

    // 2. Let size be ? GetV(strategy, "size").
    // 3. Let highWaterMark be ? GetV(strategy, "highWaterMark").
    let strategy_unpacker = StrategyUnpacker::new(i, raw_strategy)?;

    // 4. Let type be ? GetV(underlyingSink, "type").
    let r#type = i.Get(&underlying_sink, "type")?;
    // 5. If type is not undefined, throw a RangeError exception.
    if !i.IsUndefined(&r#type) {
        return Err(i.RangeError(&Units("Invalid type is specified")));
    }

    // 6. Let sizeAlgorithm be ? MakeSizeAlgorithmFromSizeFunction(size).
    let size_algorithm = strategy_unpacker.MakeSizeAlgorithm(i)?;
    // 7-8. highWaterMark, default 1, validated.
    let high_water_mark = strategy_unpacker.GetHighWaterMark(i, 1.0)?;

    // 9. Perform ? SetUpWritableStreamDefaultControllerFromUnderlyingSink(this,
    //    underlyingSink, highWaterMark, sizeAlgorithm).
    WritableStreamDefaultController::SetUpFromUnderlyingSink(
        i,
        &stream,
        &underlying_sink,
        high_water_mark,
        size_algorithm,
        abort,
    )?;
    Ok(stream)
}

/// WritableStream::Create(script_state, start, write, close, abort, hwm,
/// size) (writable_stream.cc:176-210, CreateWritableStream in the
/// standard): a stream over native algorithms.
#[allow(clippy::too_many_arguments)]
pub(super) fn CreateWithAlgorithms(
    i: &dyn ScriptInvocation,
    start_algorithm: StreamStartAlgorithm,
    write_algorithm: StreamAlgorithm,
    close_algorithm: StreamAlgorithm,
    abort_algorithm: StreamAlgorithm,
    high_water_mark: f64,
    size_algorithm: StrategySizeAlgorithm,
    abort: Rc<AbortController>,
) -> Result<Rc<WritableStream>, Value> {
    // 3. Let stream be ObjectCreate(the original value of WritableStream's
    //    prototype property).
    // 4. Perform ! InitializeWritableStream(stream).
    let stream = WritableStream::new();
    // 5. Let controller be ObjectCreate(the original value of
    //    WritableStreamDefaultController's prototype property).
    let controller = WritableStreamDefaultController::new();
    // 6. Perform ? SetUpWritableStreamDefaultController(stream, controller,
    //    startAlgorithm, writeAlgorithm, closeAlgorithm, abortAlgorithm,
    //    highWaterMark, sizeAlgorithm).
    WritableStreamDefaultController::SetUp(
        i,
        &stream,
        &controller,
        start_algorithm,
        write_algorithm,
        close_algorithm,
        abort_algorithm,
        high_water_mark,
        size_algorithm,
        abort,
    )?;
    // 7. Return stream.
    Ok(stream)
}

/// WritableStream::AcquireDefaultWriter (writable_stream.cc:326-339).
pub fn AcquireDefaultWriter(
    i: &dyn ScriptInvocation,
    stream: &Rc<WritableStream>,
) -> Result<Rc<WritableStreamDefaultWriter>, Value> {
    // 1. Return ? Construct(WritableStreamDefaultWriter, « stream »).
    WritableStreamDefaultWriter::Create(i, stream)
}

/// WritableStream::Abort (writable_stream.cc:341-403). `None` only when the
/// realm cannot create a promise.
pub fn Abort(i: &dyn ScriptInvocation, stream: &Rc<WritableStream>, mut reason: Value) -> Option<ScriptPromise> {
    // 1. If stream.[[state]] is "closed" or "errored", return a promise
    //    resolved with undefined.
    if matches!(stream.state.get(), WritableState::Closed | WritableState::Errored) {
        return ToResolvedUndefinedPromise(i);
    }

    // 2. Signal abort on stream.[[controller]].[[abortController]] with
    //    reason.
    if let Some(controller) = stream.Controller() {
        controller.Abort(i, reason.clone());
    }

    // 3. Let state be stream.[[state]].
    let state = stream.state.get();

    // 4. If state is "closed" or "errored", return a promise resolved with
    //    undefined.
    if matches!(state, WritableState::Closed | WritableState::Errored) {
        return ToResolvedUndefinedPromise(i);
    }

    // 5. If stream.[[pendingAbortRequest]] is not undefined, return
    //    stream.[[pendingAbortRequest]]'s promise.
    if let Some(request) = &*stream.pending_abort_request.borrow() {
        return Some(request.resolver.Promise());
    }

    // 7-8. If state is "erroring", wasAlreadyErroring is true and reason is
    //      undefined.
    let was_already_erroring = state == WritableState::Erroring;
    if was_already_erroring {
        reason = i.Undefined();
    }

    // 9. Let promise be a new promise.
    let resolver = StreamPromiseResolver::Create(i)?;

    // 10. Set stream.[[pendingAbortRequest]] to a new pending abort request.
    *stream.pending_abort_request.borrow_mut() = Some(PendingAbortRequest {
        resolver: resolver.clone(),
        reason: reason.clone(),
        was_already_erroring,
    });

    // 11. If wasAlreadyErroring is false, perform !
    //     WritableStreamStartErroring(stream, reason).
    if !was_already_erroring {
        StartErroring(i, stream, reason);
    }

    // 12. Return promise.
    Some(resolver.Promise())
}

/// WritableStream::AddWriteRequest (writable_stream.cc:405-419).
pub(super) fn AddWriteRequest(stream: &WritableStream, resolver: Rc<StreamPromiseResolver>) {
    debug_assert!(stream.IsLocked());
    debug_assert_eq!(stream.state.get(), WritableState::Writable);
    stream.write_requests.borrow_mut().push_back(resolver);
}

/// WritableStream::Close (writable_stream.cc:421-466). `None` only when the
/// realm cannot create a promise.
pub fn Close(i: &dyn ScriptInvocation, stream: &Rc<WritableStream>) -> Option<ScriptPromise> {
    // 1. Let state be stream.[[state]].
    let state = stream.state.get();

    // 2. If state is "closed" or "errored", return a promise rejected with a
    //    TypeError exception.
    if matches!(state, WritableState::Closed | WritableState::Errored) {
        return RejectedPromise(i, CreateCannotActionOnStateStreamException(i, "close", state));
    }

    // 5. Let promise be a new promise.
    let resolver = StreamPromiseResolver::Create(i)?;

    // 6. Set stream.[[closeRequest]] to promise.
    *stream.close_request.borrow_mut() = Some(resolver.clone());

    // 7. Let writer be stream.[[writer]].
    // 8. If writer is not undefined, and stream.[[backpressure]] is true, and
    //    state is "writable", resolve writer.[[readyPromise]] with undefined.
    if let Some(writer) = stream.Writer() {
        if stream.HasBackpressure() && state == WritableState::Writable {
            writer.ReadyResolver().Resolve(i);
        }
    }

    // 9. Perform ! WritableStreamDefaultControllerClose(
    //    stream.[[writableStreamController]]).
    if let Some(controller) = stream.Controller() {
        WritableStreamDefaultController::Close(i, &controller);
    }

    // 10. Return promise.
    Some(resolver.Promise())
}

/// WritableStream::CloseQueuedOrInFlight (writable_stream.cc:468-474).
pub fn CloseQueuedOrInFlight(stream: &WritableStream) -> bool {
    stream.close_request.borrow().is_some() || stream.in_flight_close_request.borrow().is_some()
}

/// WritableStream::DealWithRejection (writable_stream.cc:476-498).
pub(super) fn DealWithRejection(i: &dyn ScriptInvocation, stream: &Rc<WritableStream>, error: Value) {
    // 2. If state is "writable",
    if stream.state.get() == WritableState::Writable {
        // a. Perform ! WritableStreamStartErroring(stream, error).
        StartErroring(i, stream, error);
        // b. Return.
        return;
    }
    // 3. Assert: state is "erroring".
    // 4. Perform ! WritableStreamFinishErroring(stream).
    FinishErroring(i, stream);
}

/// WritableStream::StartErroring (writable_stream.cc:500-540).
pub(super) fn StartErroring(i: &dyn ScriptInvocation, stream: &Rc<WritableStream>, reason: Value) {
    // 2. Assert: stream.[[state]] is "writable".
    if stream.state.get() != WritableState::Writable {
        return;
    }
    // 3. Let controller be stream.[[writableStreamController]].
    let controller = stream.Controller();

    // 5. Set stream.[[state]] to "erroring".
    stream.state.set(WritableState::Erroring);

    // 6. Set stream.[[storedError]] to reason.
    *stream.stored_error.borrow_mut() = Some(reason.clone());

    // 7. Let writer be stream.[[writer]].
    // 8. If writer is not undefined, perform !
    //    WritableStreamDefaultWriterEnsureReadyPromiseRejected(writer, reason).
    if let Some(writer) = stream.Writer() {
        WritableStreamDefaultWriter::EnsureReadyPromiseRejected(i, &writer, reason);
    }

    // 9. If ! WritableStreamHasOperationMarkedInFlight(stream) is false and
    //    controller.[[started]] is true, perform !
    //    WritableStreamFinishErroring(stream).
    if !HasOperationMarkedInFlight(stream) && controller.is_some_and(|controller| controller.Started()) {
        FinishErroring(i, stream);
    }
}

/// WritableStream::FinishErroring (writable_stream.cc:542-665).
pub(super) fn FinishErroring(i: &dyn ScriptInvocation, stream: &Rc<WritableStream>) {
    // 1. Assert: stream.[[state]] is "erroring".
    if stream.state.get() != WritableState::Erroring {
        return;
    }

    // 3. Set stream.[[state]] to "errored".
    stream.state.set(WritableState::Errored);

    // 4. Perform ! stream.[[writableStreamController]].[[ErrorSteps]]().
    if let Some(controller) = stream.Controller() {
        controller.ErrorSteps();
    }

    // 5. Let storedError be stream.[[storedError]].
    let stored_error = stream.GetStoredError(i);

    // 6-7. Reject every write request with storedError, then empty the list.
    let requests = std::mem::take(&mut *stream.write_requests.borrow_mut());
    for request in requests {
        request.Reject(i, stored_error.clone());
    }

    // 8. If stream.[[pendingAbortRequest]] is undefined,
    // 9. Let abortRequest be stream.[[pendingAbortRequest]].
    // 10. Set stream.[[pendingAbortRequest]] to undefined.
    let abort_request = stream.pending_abort_request.borrow_mut().take();
    let Some(abort_request) = abort_request else {
        // a. Perform ! WritableStreamRejectCloseAndClosedPromiseIfNeeded.
        RejectCloseAndClosedPromiseIfNeeded(i, stream);
        // b. Return.
        return;
    };

    // 11. If abortRequest.[[wasAlreadyErroring]] is true,
    if abort_request.was_already_erroring {
        // a. Reject abortRequest.[[promise]] with storedError.
        abort_request.resolver.Reject(i, stored_error);
        // b. Perform ! WritableStreamRejectCloseAndClosedPromiseIfNeeded.
        RejectCloseAndClosedPromiseIfNeeded(i, stream);
        // c. Return.
        return;
    }

    // 12. Let promise be ! stream.[[writableStreamController]].[[AbortSteps]](
    //     abortRequest.[[reason]]).
    let Some(controller) = stream.Controller() else {
        return;
    };
    let Some(promise) = controller.AbortSteps(i, abort_request.reason.clone()) else {
        return;
    };

    // 13-14. Upon fulfillment / rejection of promise.
    let resolver = abort_request.resolver;
    let (on_fulfilled_stream, on_rejected_stream) = (stream.clone(), stream.clone());
    let on_rejected_resolver = resolver.clone();
    Then(
        i,
        &promise,
        vec![stream.clone() as Rc<dyn ScriptNativeObject>],
        move |i, _| {
            // a. Resolve abortRequest.[[promise]] with undefined.
            resolver.Resolve(i);
            // b. Perform ! WritableStreamRejectCloseAndClosedPromiseIfNeeded.
            RejectCloseAndClosedPromiseIfNeeded(i, &on_fulfilled_stream);
            i.TraceNativeObject(on_fulfilled_stream.clone());
        },
        move |i, reason| {
            // a. Reject abortRequest.[[promise]] with reason.
            on_rejected_resolver.Reject(i, reason);
            // b. Perform ! WritableStreamRejectCloseAndClosedPromiseIfNeeded.
            RejectCloseAndClosedPromiseIfNeeded(i, &on_rejected_stream);
            i.TraceNativeObject(on_rejected_stream.clone());
        },
    );
}

/// WritableStream::FinishInFlightWrite (writable_stream.cc:667-679).
pub(super) fn FinishInFlightWrite(i: &dyn ScriptInvocation, stream: &WritableStream) {
    // 2. Resolve stream.[[inFlightWriteRequest]] with undefined.
    // 3. Set stream.[[inFlightWriteRequest]] to undefined.
    let taken = stream.in_flight_write_request.borrow_mut().take();
    if let Some(request) = taken {
        request.Resolve(i);
    }
}

/// WritableStream::FinishInFlightWriteWithError (writable_stream.cc:681-701).
pub(super) fn FinishInFlightWriteWithError(i: &dyn ScriptInvocation, stream: &Rc<WritableStream>, error: Value) {
    // 2. Reject stream.[[inFlightWriteRequest]] with error.
    // 3. Set stream.[[inFlightWriteRequest]] to undefined.
    let taken = stream.in_flight_write_request.borrow_mut().take();
    if let Some(request) = taken {
        request.Reject(i, error.clone());
    }
    // 5. Perform ! WritableStreamDealWithRejection(stream, error).
    DealWithRejection(i, stream, error);
}

/// WritableStream::FinishInFlightClose (writable_stream.cc:703-755).
pub(super) fn FinishInFlightClose(i: &dyn ScriptInvocation, stream: &WritableStream) {
    // 2. Resolve stream.[[inFlightCloseRequest]] with undefined.
    // 3. Set stream.[[inFlightCloseRequest]] to undefined.
    let taken = stream.in_flight_close_request.borrow_mut().take();
    if let Some(request) = taken {
        request.Resolve(i);
    }

    // 4. Let state be stream.[[state]].
    // 6. If state is "erroring",
    if stream.state.get() == WritableState::Erroring {
        // a. Set stream.[[storedError]] to undefined.
        *stream.stored_error.borrow_mut() = None;
        // b. If stream.[[pendingAbortRequest]] is not undefined, resolve its
        //    promise with undefined and set it to undefined.
        let taken = stream.pending_abort_request.borrow_mut().take();
        if let Some(request) = taken {
            request.resolver.Resolve(i);
        }
    }

    // 7. Set stream.[[state]] to "closed".
    stream.state.set(WritableState::Closed);

    // 8. Let writer be stream.[[writer]].
    // 9. If writer is not undefined, resolve writer.[[closedPromise]] with
    //    undefined.
    if let Some(writer) = stream.Writer() {
        writer.ClosedResolver().Resolve(i);
    }
}

/// WritableStream::FinishInFlightCloseWithError (writable_stream.cc:757-786).
pub(super) fn FinishInFlightCloseWithError(i: &dyn ScriptInvocation, stream: &Rc<WritableStream>, error: Value) {
    // 2. Reject stream.[[inFlightCloseRequest]] with error.
    // 3. Set stream.[[inFlightCloseRequest]] to undefined.
    let taken = stream.in_flight_close_request.borrow_mut().take();
    if let Some(request) = taken {
        request.Reject(i, error.clone());
    }

    // 5. If stream.[[pendingAbortRequest]] is not undefined, reject its
    //    promise with error and set it to undefined.
    let taken = stream.pending_abort_request.borrow_mut().take();
    if let Some(request) = taken {
        request.resolver.Reject(i, error.clone());
    }

    // 6. Perform ! WritableStreamDealWithRejection(stream, error).
    DealWithRejection(i, stream, error);
}

/// WritableStream::MarkCloseRequestInFlight (writable_stream.cc:788-801).
pub(super) fn MarkCloseRequestInFlight(stream: &WritableStream) {
    // 3. Set stream.[[inFlightCloseRequest]] to stream.[[closeRequest]].
    // 4. Set stream.[[closeRequest]] to undefined.
    let request = stream.close_request.borrow_mut().take();
    *stream.in_flight_close_request.borrow_mut() = request;
}

/// WritableStream::MarkFirstWriteRequestInFlight (writable_stream.cc:803-821).
pub(super) fn MarkFirstWriteRequestInFlight(stream: &WritableStream) {
    // 3-5. The first write request becomes the in-flight write request.
    let request = stream.write_requests.borrow_mut().pop_front();
    *stream.in_flight_write_request.borrow_mut() = request;
}

/// WritableStream::UpdateBackpressure (writable_stream.cc:823-856).
pub(super) fn UpdateBackpressure(i: &dyn ScriptInvocation, stream: &WritableStream, backpressure: bool) {
    // 1. Assert: stream.[[state]] is "writable".
    // 2. Assert: ! WritableStreamCloseQueuedOrInFlight(stream) is false.
    // 3. Let writer be stream.[[writer]].
    // 4. If writer is not undefined and backpressure is not
    //    stream.[[backpressure]],
    if let Some(writer) = stream.Writer() {
        if backpressure != stream.has_backpressure.get() {
            if backpressure {
                // a. Set writer.[[readyPromise]] to a new promise.
                writer.ResetReadyPromise(i);
            } else {
                // b.ii. Resolve writer.[[readyPromise]] with undefined.
                writer.ReadyResolver().Resolve(i);
            }
        }
    }
    // 5. Set stream.[[backpressure]] to backpressure.
    stream.has_backpressure.set(backpressure);
}

/// WritableStream::CreateCannotActionOnStateStreamMessage
/// (writable_stream.cc:883-891).
pub(super) fn CreateCannotActionOnStateStreamMessage(action: &str, state_name: &str) -> Vec<u16> {
    Units(&format!("Cannot {action} a {state_name} writable stream"))
}

/// WritableStream::CreateCannotActionOnStateStreamException
/// (writable_stream.cc:893-912).
pub(super) fn CreateCannotActionOnStateStreamException(
    i: &dyn ScriptInvocation,
    action: &str,
    state: WritableState,
) -> Value {
    let state_name = match state {
        WritableState::Closed => "CLOSED",
        _ => "ERRORED",
    };
    i.TypeError(&CreateCannotActionOnStateStreamMessage(action, state_name))
}

/// WritableStream::HasOperationMarkedInFlight (writable_stream.cc:993-999).
pub(super) fn HasOperationMarkedInFlight(stream: &WritableStream) -> bool {
    stream.in_flight_write_request.borrow().is_some() || stream.in_flight_close_request.borrow().is_some()
}

/// WritableStream::RejectCloseAndClosedPromiseIfNeeded
/// (writable_stream.cc:1001-1036).
pub(super) fn RejectCloseAndClosedPromiseIfNeeded(i: &dyn ScriptInvocation, stream: &WritableStream) {
    let stored_error = stream.GetStoredError(i);
    // 2. If stream.[[closeRequest]] is not undefined, reject it with
    //    stream.[[storedError]] and set it to undefined.
    let taken = stream.close_request.borrow_mut().take();
    if let Some(request) = taken {
        request.Reject(i, stored_error.clone());
    }
    // 3. Let writer be stream.[[writer]].
    // 4. If writer is not undefined, reject writer.[[closedPromise]] with
    //    stream.[[storedError]] and mark it handled.
    if let Some(writer) = stream.Writer() {
        writer.ClosedResolver().RejectHandled(i, stored_error);
    }
}
