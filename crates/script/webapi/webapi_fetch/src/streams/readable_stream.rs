//! ReadableStream (Blink core/streams/readable_stream.cc / .h at 6c1d401f):
//! the stream's state machine and the abstract operations its controller
//! and readers call.
//!
//! Every algorithm runs in the Window's ScriptState invocation (`i`), where
//! Blink runs it with a ScriptState: promises, author callbacks and the
//! read results are created there. The stream, its default controller and
//! its default reader are native objects of the Window's wrapper store; the
//! script values they retain (stored error, queued chunks, algorithms,
//! promise resolvers) are published by their Trace (VisitScriptValues /
//! VisitNativeObjects) after each change, as Blink's Trace methods visit
//! the same members.

use super::miscellaneous_operations::{
    RejectedPromise, ScriptValueToObject, StrategyUnpacker, StreamAlgorithm,
    StreamStartAlgorithm, ToResolvedUndefinedPromise,
};
use super::array_buffer::ArrayBuffers;
use super::readable_byte_stream_controller::{ReadIntoRequest, ReadableByteStreamController};
use super::readable_stream_byob_reader::ReadableStreamBYOBReader;
use super::readable_stream_default_controller::ReadableStreamDefaultController;
use super::readable_stream_default_reader::{ReadRequest, ReadableStreamDefaultReader};
use interaction::script::{
    PromiseReaction, ScriptInvocation, ScriptNativeObject, ScriptPromise, Value,
};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    rc::Rc,
};

fn Units(message: &str) -> Vec<u16> {
    message.encode_utf16().collect()
}

/// ReadableStream::State (readable_stream.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Readable,
    Closed,
    Errored,
}

/// ReadableStreamController (readable_stream_controller.h): the stream's
/// default or byte controller.
#[derive(Clone)]
pub enum ReadableStreamController {
    Default(Rc<ReadableStreamDefaultController>),
    Byte(Rc<ReadableByteStreamController>),
}

/// ReadableStreamGenericReader (readable_stream_generic_reader.h): the
/// stream's default or BYOB reader.
#[derive(Clone)]
pub enum ReadableStreamReader {
    Default(Rc<ReadableStreamDefaultReader>),
    BYOB(Rc<ReadableStreamBYOBReader>),
}

impl ReadableStreamReader {
    fn AsNative(&self) -> Rc<dyn ScriptNativeObject> {
        match self {
            Self::Default(reader) => reader.clone(),
            Self::BYOB(reader) => reader.clone(),
        }
    }
}

/// ReadableStream (readable_stream.h): `readable_stream_controller_` is a
/// ReadableStreamDefaultController or a ReadableByteStreamController,
/// `reader_` a ReadableStreamDefaultReader or a ReadableStreamBYOBReader.
pub struct ReadableStream {
    pub(super) state: Cell<State>,
    pub(super) is_disturbed: Cell<bool>,
    pub(super) stored_error: RefCell<Option<Value>>,
    pub(super) readable_stream_controller: RefCell<Option<ReadableStreamController>>,
    pub(super) reader: RefCell<Option<ReadableStreamReader>>,
}

impl ScriptNativeObject for ReadableStream {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "ReadableStream"
    }
    // ReadableStream::Trace (readable_stream.cc:1027-1032).
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        if let Some(error) = self.stored_error.borrow().clone() {
            visit(error);
        }
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        match self.readable_stream_controller.borrow().clone() {
            Some(ReadableStreamController::Default(controller)) => visit(controller),
            Some(ReadableStreamController::Byte(controller)) => visit(controller),
            None => {}
        }
        if let Some(reader) = self.reader.borrow().clone() {
            visit(reader.AsNative());
        }
    }
}

impl ReadableStream {
    /// ReadableStream::ReadableStream + Initialize (readable_stream.cc:
    /// 482-483, 834-845): state "readable", no reader, no stored error,
    /// not disturbed.
    fn new() -> Rc<Self> {
        Rc::new(Self {
            state: Cell::new(State::Readable),
            is_disturbed: Cell::new(false),
            stored_error: RefCell::new(None),
            readable_stream_controller: RefCell::new(None),
            reader: RefCell::new(None),
        })
    }

    /// IsReadableStreamLocked (readable_stream.h): a reader is attached.
    pub fn IsLocked(&self) -> bool {
        self.reader.borrow().is_some()
    }

    /// ReadableStream::IsDisturbed (readable_stream.h).
    pub fn IsDisturbed(&self) -> bool {
        self.is_disturbed.get()
    }

    pub fn IsReadable(&self) -> bool {
        self.state.get() == State::Readable
    }

    /// The stream's controller when it is a ReadableStreamDefaultController.
    pub(super) fn Controller(&self) -> Option<Rc<ReadableStreamDefaultController>> {
        match &*self.readable_stream_controller.borrow() {
            Some(ReadableStreamController::Default(controller)) => Some(controller.clone()),
            _ => None,
        }
    }

    /// stream.[[controller]], default or byte.
    pub(super) fn ControllerVariant(&self) -> Option<ReadableStreamController> {
        self.readable_stream_controller.borrow().clone()
    }

    /// The stream's controller when it is a ReadableByteStreamController.
    pub(super) fn ByteController(&self) -> Option<Rc<ReadableByteStreamController>> {
        match &*self.readable_stream_controller.borrow() {
            Some(ReadableStreamController::Byte(controller)) => Some(controller.clone()),
            _ => None,
        }
    }

    /// The stream's reader when it is a ReadableStreamDefaultReader.
    pub(super) fn Reader(&self) -> Option<Rc<ReadableStreamDefaultReader>> {
        match &*self.reader.borrow() {
            Some(ReadableStreamReader::Default(reader)) => Some(reader.clone()),
            _ => None,
        }
    }

    /// The stream's reader when it is a ReadableStreamBYOBReader.
    pub(super) fn BYOBReader(&self) -> Option<Rc<ReadableStreamBYOBReader>> {
        match &*self.reader.borrow() {
            Some(ReadableStreamReader::BYOB(reader)) => Some(reader.clone()),
            _ => None,
        }
    }

    /// ReadableStream::HasDefaultReader (readable_stream.cc).
    pub(super) fn HasDefaultReader(&self) -> bool {
        self.Reader().is_some()
    }

    /// ReadableStream::HasBYOBReader (readable_stream.cc).
    pub(super) fn HasBYOBReader(&self) -> bool {
        self.BYOBReader().is_some()
    }

    /// ReadableStream::GetStoredError (readable_stream.cc:1017-1020).
    pub(super) fn GetStoredError(&self, i: &dyn ScriptInvocation) -> Value {
        self.stored_error
            .borrow()
            .clone()
            .unwrap_or_else(|| i.Undefined())
    }
}

/// ReadableStream::Create(script_state, underlying_source, strategy) and
/// InitInternal (readable_stream.cc:287-299, 682-791): the
/// `new ReadableStream(underlyingSource, strategy)` constructor. An `Err`
/// is the exception the constructor throws.
pub fn Create(
    i: &dyn ScriptInvocation,
    raw_underlying_source: Value,
    raw_strategy: Value,
    array_buffers: Option<ArrayBuffers>,
) -> Result<Rc<ReadableStream>, Value> {
    // 1. Perform ! InitializeReadableStream(this).
    let stream = ReadableStream::new();

    // The object conversions implicit in the standard.
    let underlying_source = ScriptValueToObject(i, raw_underlying_source)?;

    // 2. Let size be ? GetV(strategy, "size").
    // 3. Let highWaterMark be ? GetV(strategy, "highWaterMark").
    let strategy_unpacker = StrategyUnpacker::new(i, raw_strategy)?;

    // 4. Let type be ? GetV(underlyingSource, "type").
    let r#type = i.Get(&underlying_source, "type")?;
    if !i.IsUndefined(&r#type) {
        // 5. Let typeString be ? ToString(type).
        let type_string = i.ToString(&r#type)?;
        // 6. If typeString is "bytes",
        if String::from_utf16_lossy(&type_string) == "bytes" {
            //   a. If strategy.[[size]] is not undefined, throw a RangeError.
            if !strategy_unpacker.IsSizeUndefined(i) {
                return Err(i.RangeError(&Units(
                    "Cannot create byte stream with size() defined on the strategy",
                )));
            }
            //   b. Let highWaterMark be ? ExtractHighWaterMark(strategy, 0).
            let high_water_mark = strategy_unpacker.GetHighWaterMark(i, 0.0)?;
            //   c. Perform ? SetUpReadableByteStreamControllerFromUnderlyingSource(
            //      this, underlyingSource, highWaterMark).
            let Some(array_buffers) = array_buffers else {
                return Err(i.TypeError(&Units("The realm's ArrayBuffer operations are unavailable")));
            };
            ReadableByteStreamController::SetUpFromUnderlyingSource(
                i,
                &stream,
                &underlying_source,
                high_water_mark,
                array_buffers,
            )?;
            return Ok(stream);
        }
        // 8. Otherwise, throw a RangeError exception.
        return Err(i.RangeError(&Units("Invalid type is specified")));
    }

    // 7. Otherwise, if type is undefined,
    //   a. Let sizeAlgorithm be ? MakeSizeAlgorithmFromSizeFunction(size).
    let size_algorithm = strategy_unpacker.MakeSizeAlgorithm(i)?;
    //   b. If highWaterMark is undefined, let highWaterMark be 1.
    //   c. Set highWaterMark to ? ValidateAndNormalizeHighWaterMark(
    //      highWaterMark).
    let high_water_mark = strategy_unpacker.GetHighWaterMark(i, 1.0)?;

    // 4. Perform ? SetUpReadableStreamDefaultControllerFromUnderlyingSource
    //  (this, underlyingSource, highWaterMark, sizeAlgorithm).
    ReadableStreamDefaultController::SetUpFromUnderlyingSource(
        i,
        &stream,
        &underlying_source,
        high_water_mark,
        size_algorithm,
    )?;
    Ok(stream)
}

/// ReadableStream::Create(script_state, start, pull, cancel, hwm, size)
/// (readable_stream.cc:349-387, CreateReadableStream in the standard): a
/// stream over native algorithms (a TransformStream's readable side). `Err`
/// is the exception the start algorithm threw.
pub(super) fn CreateWithAlgorithms(
    i: &dyn ScriptInvocation,
    start_algorithm: StreamStartAlgorithm,
    pull_algorithm: StreamAlgorithm,
    cancel_algorithm: StreamAlgorithm,
    high_water_mark: f64,
    size_algorithm: super::miscellaneous_operations::StrategySizeAlgorithm,
) -> Result<Rc<ReadableStream>, Value> {
    // 3. Let stream be ObjectCreate(the original value of ReadableStream's
    //    prototype property).
    // 4. Perform ! InitializeReadableStream(stream).
    let stream = ReadableStream::new();
    // 5. Let controller be ObjectCreate(the original value of
    //    ReadableStreamDefaultController's prototype property).
    let controller = ReadableStreamDefaultController::new();
    // 6. Perform ? SetUpReadableStreamDefaultController(stream, controller,
    //    startAlgorithm, pullAlgorithm, cancelAlgorithm, highWaterMark,
    //    sizeAlgorithm).
    ReadableStreamDefaultController::SetUp(
        i,
        &stream,
        &controller,
        start_algorithm,
        pull_algorithm,
        cancel_algorithm,
        high_water_mark,
        size_algorithm,
    )?;
    // 7. Return stream.
    Ok(stream)
}

/// The stream of a body whose bytes are all received (Blink's
/// BodyStreamBuffer over a BytesConsumer, body_stream_buffer.cc:128-167,
/// whose underlying source delivers the consumer's bytes and then closes
/// the stream): ReadableStream::Create(start, pull, cancel, 1, default
/// size) (readable_stream.cc:349-387) with trivial algorithms, the bytes
/// enqueued as one Uint8Array chunk (`chunk`, none for an empty body) and
/// the controller closed. Blink's stream is a byte stream (CreateByteStream,
/// body_stream_buffer.cc:146); this one has a default controller, so it
/// has no BYOB reader.
pub fn CreateBodyStream(i: &dyn ScriptInvocation, chunk: Option<Value>) -> Rc<ReadableStream> {
    let stream = ReadableStream::new();
    let controller = ReadableStreamDefaultController::new();
    // The trivial start algorithm cannot throw.
    let _ = ReadableStreamDefaultController::SetUp(
        i,
        &stream,
        &controller,
        StreamStartAlgorithm::Trivial,
        StreamAlgorithm::Trivial,
        StreamAlgorithm::Trivial,
        1.0,
        super::miscellaneous_operations::StrategySizeAlgorithm::Default,
    );
    if let Some(chunk) = chunk {
        // The default size algorithm cannot throw.
        let _ = ReadableStreamDefaultController::Enqueue(i, &controller, chunk);
    }
    if ReadableStreamDefaultController::CanCloseOrEnqueue(&controller) {
        ReadableStreamDefaultController::Close(i, &controller);
    }
    stream
}

/// ReadableStream::AcquireDefaultReader (readable_stream.cc:796-813).
pub fn AcquireDefaultReader(
    i: &dyn ScriptInvocation,
    stream: &Rc<ReadableStream>,
) -> Result<Rc<ReadableStreamDefaultReader>, Value> {
    // 1. Let reader by a new ReadableStreamDefaultReader.
    // 2. Perform ? SetUpReadableStreamReader(reader, stream).
    let reader = ReadableStreamDefaultReader::new();
    ReadableStreamDefaultReader::SetUpDefaultReader(i, &reader, stream)?;
    // 3. Return reader.
    Ok(reader)
}

/// ReadableStream::LockAndDisturb (readable_stream.cc:882-896).
pub fn LockAndDisturb(i: &dyn ScriptInvocation, stream: &Rc<ReadableStream>) {
    if stream.reader.borrow().is_some() {
        return;
    }
    // Since the stream is not locked, AcquireDefaultReader cannot fail.
    let _ = AcquireDefaultReader(i, stream);
    stream.is_disturbed.set(true);
}

/// ReadableStream::AddReadRequest (readable_stream.cc:1053-1069).
pub(super) fn AddReadRequest(stream: &ReadableStream, read_request: Rc<dyn ReadRequest>) {
    // 2. Assert: stream.[[state]] is "readable".
    debug_assert_eq!(stream.state.get(), State::Readable);
    // 3. Append readRequest to stream.[[reader]].[[readRequests]].
    if let Some(reader) = stream.Reader() {
        reader.read_requests.borrow_mut().push_back(read_request);
    }
}

/// A fulfillment step that resolves `capability`'s promise with undefined
/// and a rejection step that rejects it with the reason: Blink's
/// `promise.Then(script_state, ResolveUndefinedFunction)`, whose derived
/// promise fulfils with undefined and rejects with the source's reason.
struct SettleDerived {
    settle: Value,
    with_undefined: bool,
}

impl PromiseReaction for SettleDerived {
    fn React(&self, i: &dyn ScriptInvocation, value: Value) {
        let argument = if self.with_undefined { i.Undefined() } else { value };
        let _ = i.Call(&self.settle, &i.Undefined(), &[argument]);
    }
}

/// ReadableStream::Cancel (readable_stream.cc:1071-1136). `None` only when
/// the realm cannot create promises.
pub fn Cancel(
    i: &dyn ScriptInvocation,
    stream: &Rc<ReadableStream>,
    reason: Value,
) -> Option<ScriptPromise> {
    // 1. Set stream.[[disturbed]] to true.
    stream.is_disturbed.set(true);

    // 2. If stream.[[state]] is "closed", return a promise resolved with
    //    undefined.
    match stream.state.get() {
        State::Closed => return ToResolvedUndefinedPromise(i),
        // 3. If stream.[[state]] is "errored", return a promise rejected with
        //    stream.[[storedError]].
        State::Errored => return RejectedPromise(i, stream.GetStoredError(i)),
        State::Readable => {}
    }

    // 4. Perform ! ReadableStreamClose(stream).
    Close(i, stream);

    // 5. Let reader be stream.[[reader]].
    // 6. If reader is not undefined and reader implements
    //    ReadableStreamBYOBReader,
    if let Some(reader) = stream.BYOBReader() {
        //   a. Let readIntoRequests be reader.[[readIntoRequests]].
        //   b. Set reader.[[readIntoRequests]] to an empty list.
        let requests = std::mem::take(&mut *reader.read_into_requests.borrow_mut());
        //   c. For each readIntoRequest of readIntoRequests, perform
        //      readIntoRequest's close steps, given undefined.
        for request in requests {
            request.CloseSteps(i, i.Undefined());
        }
    }

    // 7. Let sourceCancelPromise be !
    //    stream.[[controller]].[[CancelSteps]](reason).
    let source_cancel_promise = match stream.ControllerVariant()? {
        ReadableStreamController::Default(controller) => {
            ReadableStreamDefaultController::CancelSteps(i, &controller, reason)?
        }
        ReadableStreamController::Byte(controller) => {
            ReadableByteStreamController::CancelSteps(i, &controller, reason)?
        }
    };

    // 8. Return the result of reacting to sourceCancelPromise with a
    //    fulfillment step that returns undefined.
    let capability = i.NewPromiseCapability().ok()?;
    i.PerformPromiseThen(
        &source_cancel_promise,
        Rc::new(SettleDerived {
            settle: capability.resolve.clone(),
            with_undefined: true,
        }),
        Rc::new(SettleDerived {
            settle: capability.reject.clone(),
            with_undefined: false,
        }),
    )
    .ok()?;
    Some(capability.promise)
}

/// ReadableStream::Close (readable_stream.cc:1138-1176).
pub fn Close(i: &dyn ScriptInvocation, stream: &ReadableStream) {
    // 1. Assert: stream.[[state]] is "readable".
    if stream.state.get() != State::Readable {
        return;
    }

    // 2. Set stream.[[state]] to "closed".
    stream.state.set(State::Closed);

    // 3. Let reader be stream.[[reader]].
    // 4. If reader is undefined, return.
    if let Some(reader) = stream.BYOBReader() {
        if i.ContextIsValid() {
            // 5. Resolve reader.[[closedPromise]] with undefined.
            reader.ResolveClosed(i);
        }
        return;
    }
    let Some(reader) = stream.Reader() else {
        return;
    };

    // Don't resolve promises if the context has been destroyed.
    if !i.ContextIsValid() {
        return;
    }

    // 5. Resolve reader.[[closedPromise]] with undefined.
    reader.ResolveClosed(i);

    // 6. If reader implements ReadableStreamDefaultReader,
    //   a. Let readRequests be reader.[[readRequests]].
    //   b. Set reader.[[readRequests]] to an empty list.
    let requests = std::mem::take(&mut *reader.read_requests.borrow_mut());
    //   c. For each readRequest of readRequests,
    for request in requests {
        //     i. Perform readRequest's close steps.
        request.CloseSteps(i);
    }
}

/// ReadableStream::Error (readable_stream.cc:1178-1224).
pub fn Error(i: &dyn ScriptInvocation, stream: &ReadableStream, e: Value) {
    // 1. Assert: stream.[[state]] is "readable".
    if stream.state.get() != State::Readable {
        return;
    }

    // 2. Set stream.[[state]] to "errored".
    stream.state.set(State::Errored);

    // 3. Set stream.[[storedError]] to e.
    *stream.stored_error.borrow_mut() = Some(e.clone());

    // 4. Let reader be stream.[[reader]].
    // 5. If reader is undefined, return.
    if let Some(reader) = stream.BYOBReader() {
        // 6-7. Reject reader.[[closedPromise]] with e, handled.
        reader.RejectClosed(i, e.clone());
        // 9. Otherwise, perform ! ReadableStreamBYOBReaderErrorReadIntoRequests(
        //    reader, e).
        ReadableStreamBYOBReader::ErrorReadIntoRequests(i, &reader, e);
        return;
    }
    let Some(reader) = stream.Reader() else {
        return;
    };

    // 6. Reject reader.[[closedPromise]] with e.
    // 7. Set reader.[[closedPromise]].[[PromiseIsHandled]] to true.
    reader.RejectClosed(i, e.clone());

    // 8. If reader implements ReadableStreamDefaultReader,
    //   a. Perform ! ReadableStreamDefaultReaderErrorReadRequests(reader, e).
    ReadableStreamDefaultReader::ErrorReadRequests(i, &reader, e);
}

/// ReadableStream::FulfillReadRequest (readable_stream.cc:1253-1284).
pub(super) fn FulfillReadRequest(
    i: &dyn ScriptInvocation,
    stream: &ReadableStream,
    chunk: Value,
    done: bool,
) {
    // 1. Assert: ! ReadableStreamHasDefaultReader(stream) is true.
    // 2. Let reader be stream.[[reader]].
    let Some(reader) = stream.Reader() else {
        return;
    };

    // 3. Assert: reader.[[readRequests]] is not empty.
    // 4. Let readRequest be reader.[[readRequests]][0].
    // 5. Remove readRequest from reader.[[readRequests]].
    let Some(read_request) = reader.read_requests.borrow_mut().pop_front() else {
        return;
    };

    // 6. If done is true, perform readRequest's close steps.
    if done {
        read_request.CloseSteps(i);
    } else {
        // 7. Otherwise, perform readRequest's chunk steps, given chunk.
        read_request.ChunkSteps(i, chunk);
    }
}

/// ReadableStream::GetNumReadRequests (readable_stream.cc:1295-1302).
pub(super) fn GetNumReadRequests(stream: &ReadableStream) -> usize {
    // 2. Return the number of elements in stream.[[reader]].[[readRequests]].
    stream
        .Reader()
        .map_or(0, |reader| reader.read_requests.borrow().len())
}

/// ReadableStream::AddReadIntoRequest (readable_stream.cc).
pub(super) fn AddReadIntoRequest(stream: &ReadableStream, read_into_request: Rc<dyn ReadIntoRequest>) {
    // 1. Assert: stream.[[reader]] implements ReadableStreamBYOBReader.
    // 2. Assert: stream.[[state]] is "readable" or "closed".
    // 3. Append readRequest to stream.[[reader]].[[readIntoRequests]].
    if let Some(reader) = stream.BYOBReader() {
        reader.read_into_requests.borrow_mut().push_back(read_into_request);
    }
}

/// ReadableStream::FulfillReadIntoRequest (readable_stream.cc).
pub(super) fn FulfillReadIntoRequest(i: &dyn ScriptInvocation, stream: &ReadableStream, chunk: Value, done: bool) {
    // 1. Assert: ! ReadableStreamHasBYOBReader(stream) is true.
    // 2. Let reader be stream.[[reader]].
    let Some(reader) = stream.BYOBReader() else {
        return;
    };
    // 3. Assert: reader.[[readIntoRequests]] is not empty.
    // 4. Let readIntoRequest be reader.[[readIntoRequests]][0].
    // 5. Remove readIntoRequest from reader.[[readIntoRequests]].
    let Some(read_into_request) = reader.read_into_requests.borrow_mut().pop_front() else {
        return;
    };
    // 6. If done is true, perform readIntoRequest's close steps, given chunk.
    if done {
        read_into_request.CloseSteps(i, chunk);
    } else {
        // 7. Otherwise, perform readIntoRequest's chunk steps, given chunk.
        read_into_request.ChunkSteps(i, chunk);
    }
}

/// ReadableStream::GetNumReadIntoRequests (readable_stream.cc).
pub(super) fn GetNumReadIntoRequests(stream: &ReadableStream) -> usize {
    stream
        .BYOBReader()
        .map_or(0, |reader| reader.read_into_requests.borrow().len())
}

/// ReadableStream::AcquireBYOBReader (readable_stream.cc).
pub fn AcquireBYOBReader(
    i: &dyn ScriptInvocation,
    stream: &Rc<ReadableStream>,
) -> Result<Rc<ReadableStreamBYOBReader>, Value> {
    // 1. Let reader be a new ReadableStreamBYOBReader.
    // 2. Perform ? SetUpReadableStreamBYOBReader(reader, stream).
    let reader = ReadableStreamBYOBReader::new();
    ReadableStreamBYOBReader::SetUpBYOBReader(i, &reader, stream)?;
    // 3. Return reader.
    Ok(reader)
}