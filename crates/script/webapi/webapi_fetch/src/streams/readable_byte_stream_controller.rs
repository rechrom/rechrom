//! ReadableByteStreamController (Blink core/streams/
//! readable_byte_stream_controller.cc / .h and read_into_request.h at
//! 6c1d401f): the byte queue, the pending pull-into descriptors of BYOB
//! and auto-allocated reads, the BYOB request, respond / respondWithNewView,
//! enqueue, close, error and the controller's cancel / pull / release
//! steps.
//!
//! The ArrayBuffer steps (transfer, view creation, byte copies) run through
//! the realm's [`ArrayBuffers`] in the Window's ScriptState invocation; a
//! step that throws there (a detached buffer) errors as Blink's
//! ExceptionState does.

use super::array_buffer::ArrayBuffers;
use super::miscellaneous_operations::{
    CreateAlgorithmFromUnderlyingMethod, StreamAlgorithm, StreamStartAlgorithm,
    ToResolvedUndefinedPromise,
};
use super::readable_stream::{self, ReadableStream, ReadableStreamController, State};
use super::readable_stream_byob_request::ReadableStreamBYOBRequest;
use super::readable_stream_default_reader::ReadRequest;
use interaction::script::{PromiseReaction, ScriptInvocation, ScriptNativeObject, ScriptPromise, Value};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::{Rc, Weak},
};

fn Units(message: &str) -> Vec<u16> {
    message.encode_utf16().collect()
}

/// ReadIntoRequest (read_into_request.h): the steps a BYOB read performs
/// once its view is filled, the stream closed or errored.
// Kept: ReadIntoRequest, a Blink virtual class (BYOBReaderReadIntoRequest
// here; Blink's ByteStreamTeeEngine requests are not translated yet).
pub trait ReadIntoRequest {
    fn ChunkSteps(&self, i: &dyn ScriptInvocation, chunk: Value);
    fn CloseSteps(&self, i: &dyn ScriptInvocation, chunk: Value);
    fn ErrorSteps(&self, i: &dyn ScriptInvocation, e: Value);
    /// ReadIntoRequest::Trace.
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value));
}

/// ReadableByteStreamController::QueueEntry.
struct QueueEntry {
    buffer: Value,
    byte_offset: usize,
    byte_length: usize,
}

/// ReadableByteStreamController::ReaderType.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReaderType {
    Default,
    BYOB,
    None,
}

/// ReadableByteStreamController::PullIntoDescriptor.
pub(super) struct PullIntoDescriptor {
    buffer: RefCell<Value>,
    buffer_byte_length: usize,
    byte_offset: usize,
    byte_length: usize,
    bytes_filled: Cell<usize>,
    minimum_fill: usize,
    element_size: usize,
    view_constructor: String,
    reader_type: Cell<ReaderType>,
}

impl PullIntoDescriptor {
    fn Buffer(&self) -> Value {
        self.buffer.borrow().clone()
    }
}

/// ReadableByteStreamController (readable_byte_stream_controller.h). Its
/// stream is a weak back pointer, as in ReadableStreamDefaultController.
pub struct ReadableByteStreamController {
    controlled_readable_stream: RefCell<Weak<ReadableStream>>,
    array_buffers: ArrayBuffers,
    queue: RefCell<VecDeque<QueueEntry>>,
    queue_total_size: Cell<f64>,
    close_requested: Cell<bool>,
    pull_again: Cell<bool>,
    pulling: Cell<bool>,
    started: Cell<bool>,
    strategy_high_water_mark: Cell<f64>,
    pull_algorithm: RefCell<Option<StreamAlgorithm>>,
    cancel_algorithm: RefCell<Option<StreamAlgorithm>>,
    /// 0 when undefined.
    auto_allocate_chunk_size: Cell<usize>,
    pending_pull_intos: RefCell<VecDeque<Rc<PullIntoDescriptor>>>,
    byob_request: RefCell<Option<Rc<ReadableStreamBYOBRequest>>>,
}

impl ScriptNativeObject for ReadableByteStreamController {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "ReadableByteStreamController"
    }
    // ReadableByteStreamController::Trace (readable_byte_stream_controller.cc).
    // The long-lived values come first (see ReadableStreamDefaultController's
    // Trace for the slot ordering).
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        self.array_buffers.VisitScriptValues(visit);
        if let Some(algorithm) = &*self.pull_algorithm.borrow() {
            algorithm.VisitScriptValues(visit);
        }
        if let Some(algorithm) = &*self.cancel_algorithm.borrow() {
            algorithm.VisitScriptValues(visit);
        }
        for descriptor in self.pending_pull_intos.borrow().iter() {
            visit(descriptor.Buffer());
        }
        for entry in self.queue.borrow().iter() {
            visit(entry.buffer.clone());
        }
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Some(stream) = self.Stream() {
            visit(stream);
        }
        // The tee pull and cancel algorithms retain the source stream.
        for algorithm in [&self.pull_algorithm, &self.cancel_algorithm] {
            if let Some(algorithm) = &*algorithm.borrow() {
                algorithm.VisitNativeObjects(visit);
            }
        }
        if let Some(request) = self.byob_request.borrow().clone() {
            visit(request);
        }
    }
}

/// The start / pull promise reactions (readable_byte_stream_controller.cc
/// SetUp's start reactions and CallPullIfNeeded's pull reactions).
enum ControllerReaction {
    StartFulfilled,
    StartRejected,
    PullFulfilled,
    PullRejected,
}

struct ControllerReactionFunction {
    controller: Rc<ReadableByteStreamController>,
    reaction: ControllerReaction,
}

impl PromiseReaction for ControllerReactionFunction {
    fn React(&self, i: &dyn ScriptInvocation, value: Value) {
        let controller = &self.controller;
        match self.reaction {
            ControllerReaction::StartFulfilled => {
                // a. Set controller.[[started]] to true.
                controller.started.set(true);
                // b-c. Assert: [[pulling]] and [[pullAgain]] are false.
                // d. Perform ! ReadableByteStreamControllerCallPullIfNeeded.
                ReadableByteStreamController::CallPullIfNeeded(i, controller);
            }
            ControllerReaction::StartRejected => {
                // a. Perform ! ReadableByteStreamControllerError(controller, r).
                ReadableByteStreamController::Error(i, controller, value);
            }
            ControllerReaction::PullFulfilled => {
                // a. Set controller.[[pulling]] to false.
                controller.pulling.set(false);
                // b. If controller.[[pullAgain]] is true,
                if controller.pull_again.get() {
                    // i. Set controller.[[pullAgain]] to false.
                    controller.pull_again.set(false);
                    // ii. Perform ! ReadableByteStreamControllerCallPullIfNeeded.
                    ReadableByteStreamController::CallPullIfNeeded(i, controller);
                }
            }
            ControllerReaction::PullRejected => {
                // a. Perform ! ReadableByteStreamControllerError(controller, e).
                ReadableByteStreamController::Error(i, controller, value);
            }
        }
        if let Some(stream) = controller.Stream() {
            i.TraceNativeObject(stream);
        }
    }
    fn Captures(&self) -> Vec<Rc<dyn ScriptNativeObject>> {
        vec![self.controller.clone() as Rc<dyn ScriptNativeObject>]
    }
}

impl ReadableByteStreamController {
    pub(super) fn new(array_buffers: ArrayBuffers) -> Rc<Self> {
        Rc::new(Self {
            controlled_readable_stream: RefCell::new(Weak::new()),
            array_buffers,
            queue: RefCell::new(VecDeque::new()),
            queue_total_size: Cell::new(0.0),
            close_requested: Cell::new(false),
            pull_again: Cell::new(false),
            pulling: Cell::new(false),
            started: Cell::new(false),
            strategy_high_water_mark: Cell::new(0.0),
            pull_algorithm: RefCell::new(None),
            cancel_algorithm: RefCell::new(None),
            auto_allocate_chunk_size: Cell::new(0),
            pending_pull_intos: RefCell::new(VecDeque::new()),
            byob_request: RefCell::new(None),
        })
    }

    /// controller.[[stream]].
    pub(super) fn Stream(&self) -> Option<Rc<ReadableStream>> {
        self.controlled_readable_stream.borrow().upgrade()
    }

    pub(super) fn ArrayBuffers(&self) -> &ArrayBuffers {
        &self.array_buffers
    }

    fn State(&self) -> State {
        self.Stream().map_or(State::Closed, |stream| stream.state.get())
    }

    fn FirstPendingPullInto(&self) -> Option<Rc<PullIntoDescriptor>> {
        self.pending_pull_intos.borrow().front().cloned()
    }

    pub(super) fn HasPendingPullIntos(&self) -> bool {
        !self.pending_pull_intos.borrow().is_empty()
    }

    // ---- IDL members ----

    /// The `byobRequest` attribute (readable_byte_stream_controller.cc
    /// byobRequest, GetBYOBRequest).
    pub fn byobRequest(i: &dyn ScriptInvocation, controller: &Rc<Self>) -> Result<Option<Rc<ReadableStreamBYOBRequest>>, Value> {
        Self::GetBYOBRequest(i, controller)
    }

    /// The `desiredSize` attribute.
    pub fn desiredSize(&self) -> Option<f64> {
        self.GetDesiredSize()
    }

    /// The `close()` method (readable_byte_stream_controller.cc close).
    pub fn close(i: &dyn ScriptInvocation, controller: &Rc<Self>) -> Result<(), Value> {
        // 1. If this.[[closeRequested]] is true, throw a TypeError exception.
        if controller.close_requested.get() {
            return Err(i.TypeError(&Units("Cannot close a readable stream that has already been requested to be closed")));
        }
        // 2. If this.[[stream]].[[state]] is not "readable", throw a TypeError
        //    exception.
        if controller.State() != State::Readable {
            return Err(i.TypeError(&Units(
                "Cannot close a readable stream that is not in the readable state",
            )));
        }
        // 3. Perform ? ReadableByteStreamControllerClose(this).
        Self::Close(i, controller)
    }

    /// The `enqueue(chunk)` method (readable_byte_stream_controller.cc
    /// enqueue). `chunk` is an ArrayBufferView (the binding checked it).
    pub fn enqueue(i: &dyn ScriptInvocation, controller: &Rc<Self>, chunk: &Value) -> Result<(), Value> {
        let Some(facts) = controller.array_buffers.View(i, chunk)? else {
            return Err(i.TypeError(&Units(
                "Failed to execute 'enqueue' on 'ReadableByteStreamController': parameter 1 is not of type 'ArrayBufferView'.",
            )));
        };
        // 1. If chunk.[[ByteLength]] is 0, throw a TypeError exception.
        if facts.byte_length == 0 {
            return Err(i.TypeError(&Units("chunk is empty")));
        }
        // 2. If chunk.[[ViewedArrayBuffer]].[[ArrayBufferByteLength]] is 0,
        //    throw a TypeError exception.
        if facts.buffer_byte_length == 0 {
            return Err(i.TypeError(&Units("chunk's buffer is empty")));
        }
        // 3. If this.[[closeRequested]] is true, throw a TypeError exception.
        if controller.close_requested.get() {
            return Err(i.TypeError(&Units("close requested already")));
        }
        // 4. If this.[[stream]].[[state]] is not "readable", throw a TypeError
        //    exception.
        if controller.State() != State::Readable {
            return Err(i.TypeError(&Units("stream is not readable")));
        }
        // 5. Return ? ReadableByteStreamControllerEnqueue(this, chunk).
        Self::Enqueue(i, controller, facts.buffer, facts.byte_offset, facts.byte_length)
    }

    /// The `error(e)` method.
    pub fn error(i: &dyn ScriptInvocation, controller: &Rc<Self>, e: Value) {
        // 1. Perform ! ReadableByteStreamControllerError(this, e).
        Self::Error(i, controller, e);
    }

    // ---- abstract operations ----

    /// ReadableByteStreamControllerCallPullIfNeeded.
    pub(super) fn CallPullIfNeeded(i: &dyn ScriptInvocation, controller: &Rc<Self>) {
        // 1. Let shouldPull be ! ReadableByteStreamControllerShouldCallPull.
        // 2. If shouldPull is false, return.
        if !Self::ShouldCallPull(controller) {
            return;
        }
        // 3. If controller.[[pulling]] is true,
        if controller.pulling.get() {
            // a. Set controller.[[pullAgain]] to true.
            controller.pull_again.set(true);
            // b. Return.
            return;
        }
        // 5. Set controller.[[pulling]] to true.
        controller.pulling.set(true);
        // 6. Let pullPromise be the result of performing
        //    controller.[[pullAlgorithm]].
        let algorithm = controller.pull_algorithm.borrow().clone();
        let pull_promise = match algorithm {
            Some(algorithm) => algorithm.Run(i, &[]),
            None => ToResolvedUndefinedPromise(i),
        };
        let Some(pull_promise) = pull_promise else {
            return;
        };
        // 7-8. Upon fulfillment / rejection of pullPromise.
        let _ = i.PerformPromiseThen(
            &pull_promise,
            Rc::new(ControllerReactionFunction {
                controller: controller.clone(),
                reaction: ControllerReaction::PullFulfilled,
            }),
            Rc::new(ControllerReactionFunction {
                controller: controller.clone(),
                reaction: ControllerReaction::PullRejected,
            }),
        );
    }

    /// ReadableByteStreamControllerClearAlgorithms.
    fn ClearAlgorithms(controller: &Self) {
        *controller.pull_algorithm.borrow_mut() = None;
        *controller.cancel_algorithm.borrow_mut() = None;
    }

    /// ReadableByteStreamControllerClearPendingPullIntos.
    fn ClearPendingPullIntos(controller: &Self) {
        // 1. Perform ! ReadableByteStreamControllerInvalidateBYOBRequest.
        Self::InvalidateBYOBRequest(controller);
        // 2. Set controller.[[pendingPullIntos]] to a new empty list.
        controller.pending_pull_intos.borrow_mut().clear();
    }

    /// ReadableByteStreamControllerClose.
    pub(super) fn Close(i: &dyn ScriptInvocation, controller: &Rc<Self>) -> Result<(), Value> {
        // 1. Let stream be controller.[[stream]].
        let Some(stream) = controller.Stream() else {
            return Ok(());
        };
        // 2. If controller.[[closeRequested]] is true or stream.[[state]] is
        //    not "readable", return.
        if controller.close_requested.get() || stream.state.get() != State::Readable {
            return Ok(());
        }
        // 3. If controller.[[queueTotalSize]] > 0,
        if controller.queue_total_size.get() > 0.0 {
            // a. Set controller.[[closeRequested]] to true.
            controller.close_requested.set(true);
            // b. Return.
            return Ok(());
        }
        // 4. If controller.[[pendingPullIntos]] is not empty,
        if let Some(first_pending_pull_into) = controller.FirstPendingPullInto() {
            // a. Let firstPendingPullInto be controller.[[pendingPullIntos]][0].
            // b. If the remainder after dividing firstPendingPullInto's bytes
            //    filled by its element size is not 0,
            if first_pending_pull_into.bytes_filled.get() % first_pending_pull_into.element_size != 0 {
                //  i. Let e be a new TypeError exception.
                let e = i.TypeError(&Units("Insufficient bytes to fill elements in the given buffer"));
                //  ii. Perform ! ReadableByteStreamControllerError(controller, e).
                Self::Error(i, controller, e.clone());
                //  iii. Throw e.
                return Err(e);
            }
        }
        // 5. Perform ! ReadableByteStreamControllerClearAlgorithms(controller).
        Self::ClearAlgorithms(controller);
        // 6. Perform ! ReadableStreamClose(stream).
        readable_stream::Close(i, &stream);
        Ok(())
    }

    /// ReadableByteStreamControllerCommitPullIntoDescriptor.
    fn CommitPullIntoDescriptor(
        i: &dyn ScriptInvocation,
        controller: &Self,
        stream: &ReadableStream,
        pull_into_descriptor: &PullIntoDescriptor,
    ) -> Result<(), Value> {
        // 2. Let done be false.
        // 3. If stream.[[state]] is "closed", set done to true.
        let done = stream.state.get() == State::Closed;
        // 4. Let filledView be ! ReadableByteStreamControllerConvertPullIntoDescriptor.
        let filled_view = Self::ConvertPullIntoDescriptor(i, controller, pull_into_descriptor)?;
        // 5. If pullIntoDescriptor's reader type is "default",
        if pull_into_descriptor.reader_type.get() == ReaderType::Default {
            // a. Perform ! ReadableStreamFulfillReadRequest(stream, filledView, done).
            readable_stream::FulfillReadRequest(i, stream, filled_view, done);
        } else {
            // 6. Otherwise, perform ! ReadableStreamFulfillReadIntoRequest(stream,
            //    filledView, done).
            readable_stream::FulfillReadIntoRequest(i, stream, filled_view, done);
        }
        Ok(())
    }

    /// ReadableByteStreamControllerConvertPullIntoDescriptor.
    fn ConvertPullIntoDescriptor(
        i: &dyn ScriptInvocation,
        controller: &Self,
        pull_into_descriptor: &PullIntoDescriptor,
    ) -> Result<Value, Value> {
        // 1. Let bytesFilled be pullIntoDescriptor's bytes filled.
        let bytes_filled = pull_into_descriptor.bytes_filled.get();
        // 2. Let elementSize be pullIntoDescriptor's element size.
        let element_size = pull_into_descriptor.element_size;
        // 5. Let buffer be ! TransferArrayBuffer(pullIntoDescriptor's buffer).
        let buffer = controller.array_buffers.Transfer(i, &pull_into_descriptor.Buffer())?;
        // 6. Return ! Construct(pullIntoDescriptor's view constructor, «
        //    buffer, pullIntoDescriptor's byte offset, bytesFilled ÷
        //    elementSize »).
        controller.array_buffers.NewView(
            i,
            &pull_into_descriptor.view_constructor,
            &buffer,
            pull_into_descriptor.byte_offset,
            bytes_filled / element_size,
        )
    }

    /// ReadableByteStreamControllerEnqueue.
    pub(super) fn Enqueue(
        i: &dyn ScriptInvocation,
        controller: &Rc<Self>,
        buffer: Value,
        byte_offset: usize,
        byte_length: usize,
    ) -> Result<(), Value> {
        // 1. Let stream be controller.[[stream]].
        let Some(stream) = controller.Stream() else {
            return Ok(());
        };
        // 2. If controller.[[closeRequested]] is true or stream.[[state]] is
        //    not "readable", return.
        if controller.close_requested.get() || stream.state.get() != State::Readable {
            return Ok(());
        }
        let buffers = controller.array_buffers.clone();
        // 6. If ! IsDetachedBuffer(buffer) is true, throw a TypeError
        //    exception.
        if buffers.IsDetached(i, &buffer) {
            return Err(i.TypeError(&Units("chunk's buffer is detached and so cannot be enqueued")));
        }
        // 7. Let transferredBuffer be ? TransferArrayBuffer(buffer).
        let transferred_buffer = buffers.Transfer(i, &buffer)?;
        // 8. If controller.[[pendingPullIntos]] is not empty,
        if let Some(first_pending_pull_into) = controller.FirstPendingPullInto() {
            // a. Let firstPendingPullInto be controller.[[pendingPullIntos]][0].
            // b. If ! IsDetachedBuffer(firstPendingPullInto's buffer) is true,
            //    throw a TypeError exception.
            if buffers.IsDetached(i, &first_pending_pull_into.Buffer()) {
                return Err(i.TypeError(&Units(
                    "The BYOB request's buffer has been detached and so cannot be filled with an enqueued chunk",
                )));
            }
            // c. Perform ! ReadableByteStreamControllerInvalidateBYOBRequest.
            Self::InvalidateBYOBRequest(controller);
            // d. Set firstPendingPullInto's buffer to ! TransferArrayBuffer(
            //    firstPendingPullInto's buffer).
            let transferred = buffers.Transfer(i, &first_pending_pull_into.Buffer())?;
            *first_pending_pull_into.buffer.borrow_mut() = transferred;
            // e. If firstPendingPullInto's reader type is "none", perform ?
            //    ReadableByteStreamControllerEnqueueDetachedPullIntoToQueue.
            if first_pending_pull_into.reader_type.get() == ReaderType::None {
                Self::EnqueueDetachedPullIntoToQueue(i, controller, &first_pending_pull_into)?;
            }
        }
        // 9. If ! ReadableStreamHasDefaultReader(stream) is true,
        if stream.HasDefaultReader() {
            // a. Perform ! ReadableByteStreamControllerProcessReadRequestsUsingQueue.
            Self::ProcessReadRequestsUsingQueue(i, controller)?;
            // b. If ! ReadableStreamGetNumReadRequests(stream) is 0,
            if readable_stream::GetNumReadRequests(&stream) == 0 {
                //  i. Assert: controller.[[pendingPullIntos]] is empty.
                //  ii. Perform ! ReadableByteStreamControllerEnqueueChunkToQueue.
                Self::EnqueueChunkToQueue(controller, transferred_buffer, byte_offset, byte_length);
            } else {
                // c. Otherwise,
                //  i. Assert: controller.[[queue]] is empty.
                //  ii. If controller.[[pendingPullIntos]] is not empty,
                if controller.HasPendingPullIntos() {
                    //   1. Assert: the first descriptor's reader type is "default".
                    //   2. Perform ! ReadableByteStreamControllerShiftPendingPullInto.
                    Self::ShiftPendingPullInto(controller);
                }
                //  iii. Let transferredView be ! Construct(%Uint8Array%, «
                //       transferredBuffer, byteOffset, byteLength »).
                let transferred_view =
                    buffers.NewView(i, "Uint8Array", &transferred_buffer, byte_offset, byte_length)?;
                //  iv. Perform ! ReadableStreamFulfillReadRequest(stream,
                //      transferredView, false).
                readable_stream::FulfillReadRequest(i, &stream, transferred_view, false);
            }
        } else if stream.HasBYOBReader() {
            // 10. Otherwise, if ! ReadableStreamHasBYOBReader(stream) is true,
            //   a. Perform ! ReadableByteStreamControllerEnqueueChunkToQueue.
            Self::EnqueueChunkToQueue(controller, transferred_buffer, byte_offset, byte_length);
            //   b. Perform ! ReadableByteStreamControllerProcessPullIntoDescriptorsUsingQueue.
            Self::ProcessPullIntoDescriptorsUsingQueue(i, controller)?;
        } else {
            // 11. Otherwise,
            //   b. Perform ! ReadableByteStreamControllerEnqueueChunkToQueue.
            Self::EnqueueChunkToQueue(controller, transferred_buffer, byte_offset, byte_length);
        }
        // 12. Perform ! ReadableByteStreamControllerCallPullIfNeeded(controller).
        Self::CallPullIfNeeded(i, controller);
        Ok(())
    }

    /// ReadableByteStreamControllerEnqueueChunkToQueue.
    fn EnqueueChunkToQueue(controller: &Self, buffer: Value, byte_offset: usize, byte_length: usize) {
        // 1. Append a new readable byte stream queue entry with buffer
        //    buffer, byte offset byteOffset, and byte length byteLength to
        //    controller.[[queue]].
        controller.queue.borrow_mut().push_back(QueueEntry {
            buffer,
            byte_offset,
            byte_length,
        });
        // 2. Set controller.[[queueTotalSize]] to controller.[[queueTotalSize]]
        //    + byteLength.
        controller
            .queue_total_size
            .set(controller.queue_total_size.get() + byte_length as f64);
    }

    /// ReadableByteStreamControllerEnqueueClonedChunkToQueue.
    fn EnqueueClonedChunkToQueue(
        i: &dyn ScriptInvocation,
        controller: &Rc<Self>,
        buffer: &Value,
        byte_offset: usize,
        byte_length: usize,
    ) -> Result<(), Value> {
        // 1. Let cloneResult be CloneArrayBuffer(buffer, byteOffset,
        //    byteLength, %ArrayBuffer%).
        match controller.array_buffers.Clone(i, buffer, byte_offset, byte_offset + byte_length) {
            // 3. Perform ! ReadableByteStreamControllerEnqueueChunkToQueue(
            //    controller, cloneResult.[[Value]], 0, byteLength).
            Ok(clone) => {
                Self::EnqueueChunkToQueue(controller, clone, 0, byte_length);
                Ok(())
            }
            // 2. If cloneResult is an abrupt completion,
            Err(e) => {
                //  a. Perform ! ReadableByteStreamControllerError(controller,
                //     cloneResult.[[Value]]).
                Self::Error(i, controller, e.clone());
                //  b. Return cloneResult.
                Err(e)
            }
        }
    }

    /// ReadableByteStreamControllerEnqueueDetachedPullIntoToQueue.
    fn EnqueueDetachedPullIntoToQueue(
        i: &dyn ScriptInvocation,
        controller: &Rc<Self>,
        pull_into_descriptor: &PullIntoDescriptor,
    ) -> Result<(), Value> {
        // 1. Assert: pullIntoDescriptor's reader type is "none".
        // 2. If pullIntoDescriptor's bytes filled > 0, perform ?
        //    ReadableByteStreamControllerEnqueueClonedChunkToQueue(controller,
        //    pullIntoDescriptor's buffer, pullIntoDescriptor's byte offset,
        //    pullIntoDescriptor's bytes filled).
        if pull_into_descriptor.bytes_filled.get() > 0 {
            Self::EnqueueClonedChunkToQueue(
                i,
                controller,
                &pull_into_descriptor.Buffer(),
                pull_into_descriptor.byte_offset,
                pull_into_descriptor.bytes_filled.get(),
            )?;
        }
        // 3. Perform ! ReadableByteStreamControllerShiftPendingPullInto(controller).
        Self::ShiftPendingPullInto(controller);
        Ok(())
    }

    /// ReadableByteStreamControllerError.
    pub(super) fn Error(i: &dyn ScriptInvocation, controller: &Rc<Self>, e: Value) {
        // 1. Let stream be controller.[[stream]].
        let Some(stream) = controller.Stream() else {
            return;
        };
        // 2. If stream.[[state]] is not "readable", return.
        if stream.state.get() != State::Readable {
            return;
        }
        // 3. Perform ! ReadableByteStreamControllerClearPendingPullIntos.
        Self::ClearPendingPullIntos(controller);
        // 4. Perform ! ResetQueue(controller).
        controller.queue.borrow_mut().clear();
        controller.queue_total_size.set(0.0);
        // 5. Perform ! ReadableByteStreamControllerClearAlgorithms(controller).
        Self::ClearAlgorithms(controller);
        // 6. Perform ! ReadableStreamError(stream, e).
        readable_stream::Error(i, &stream, e);
    }

    /// ReadableByteStreamControllerFillHeadPullIntoDescriptor.
    fn FillHeadPullIntoDescriptor(size: usize, pull_into_descriptor: &PullIntoDescriptor) {
        // 2. Set pullIntoDescriptor's bytes filled to bytes filled + size.
        pull_into_descriptor
            .bytes_filled
            .set(pull_into_descriptor.bytes_filled.get() + size);
    }

    /// ReadableByteStreamControllerFillPullIntoDescriptorFromQueue.
    fn FillPullIntoDescriptorFromQueue(
        i: &dyn ScriptInvocation,
        controller: &Self,
        pull_into_descriptor: &PullIntoDescriptor,
    ) -> Result<bool, Value> {
        let bytes_filled = pull_into_descriptor.bytes_filled.get();
        let queue_total_size = controller.queue_total_size.get() as usize;
        // 1. Let maxBytesToCopy be min(controller.[[queueTotalSize]],
        //    pullIntoDescriptor's byte length − bytes filled).
        let max_bytes_to_copy = queue_total_size.min(pull_into_descriptor.byte_length - bytes_filled);
        // 2. Let maxBytesFilled be bytes filled + maxBytesToCopy.
        let max_bytes_filled = bytes_filled + max_bytes_to_copy;
        // 3. Let totalBytesToCopyRemaining be maxBytesToCopy.
        let mut total_bytes_to_copy_remaining = max_bytes_to_copy;
        // 4. Let ready be false.
        let mut ready = false;
        // 6. Let remainderBytes be the remainder after dividing maxBytesFilled
        //    by pullIntoDescriptor's element size.
        let remainder_bytes = max_bytes_filled % pull_into_descriptor.element_size;
        // 7. Let maxAlignedBytes be maxBytesFilled − remainderBytes.
        let max_aligned_bytes = max_bytes_filled - remainder_bytes;
        // 8. If maxAlignedBytes ≥ pullIntoDescriptor's minimum fill,
        if max_aligned_bytes >= pull_into_descriptor.minimum_fill {
            //  a. Set totalBytesToCopyRemaining to maxAlignedBytes − bytes filled.
            total_bytes_to_copy_remaining = max_aligned_bytes - bytes_filled;
            //  b. Set ready to true.
            ready = true;
        }
        // 9. Let queue be controller.[[queue]].
        // 10. While totalBytesToCopyRemaining > 0,
        while total_bytes_to_copy_remaining > 0 {
            //  a. Let headOfQueue be queue[0].
            let (head_buffer, head_offset, head_length) = {
                let queue = controller.queue.borrow();
                let Some(head) = queue.front() else {
                    break;
                };
                (head.buffer.clone(), head.byte_offset, head.byte_length)
            };
            //  b. Let bytesToCopy be min(totalBytesToCopyRemaining,
            //     headOfQueue's byte length).
            let bytes_to_copy = total_bytes_to_copy_remaining.min(head_length);
            //  c. Let destStart be pullIntoDescriptor's byte offset +
            //     pullIntoDescriptor's bytes filled.
            let dest_start = pull_into_descriptor.byte_offset + pull_into_descriptor.bytes_filled.get();
            //  f. Perform ! CopyDataBlockBytes(descriptor's buffer, destStart,
            //     headOfQueue's buffer, headOfQueue's byte offset, bytesToCopy).
            controller.array_buffers.Copy(
                i,
                &pull_into_descriptor.Buffer(),
                dest_start,
                &head_buffer,
                head_offset,
                bytes_to_copy,
            )?;
            {
                let mut queue = controller.queue.borrow_mut();
                //  g. If headOfQueue's byte length is bytesToCopy, remove queue[0].
                if head_length == bytes_to_copy {
                    queue.pop_front();
                } else if let Some(head) = queue.front_mut() {
                    //  h. Otherwise, advance the head's byte offset and shrink
                    //     its byte length by bytesToCopy.
                    head.byte_offset += bytes_to_copy;
                    head.byte_length -= bytes_to_copy;
                }
            }
            //  i. Set controller.[[queueTotalSize]] to controller.[[queueTotalSize]]
            //     − bytesToCopy.
            controller
                .queue_total_size
                .set(controller.queue_total_size.get() - bytes_to_copy as f64);
            //  j. Perform ! ReadableByteStreamControllerFillHeadPullIntoDescriptor(
            //     controller, bytesToCopy, pullIntoDescriptor).
            Self::FillHeadPullIntoDescriptor(bytes_to_copy, pull_into_descriptor);
            //  k. Set totalBytesToCopyRemaining to totalBytesToCopyRemaining −
            //     bytesToCopy.
            total_bytes_to_copy_remaining -= bytes_to_copy;
        }
        // 13. Return ready.
        Ok(ready)
    }

    /// ReadableByteStreamControllerFillReadRequestFromQueue.
    fn FillReadRequestFromQueue(
        i: &dyn ScriptInvocation,
        controller: &Rc<Self>,
        read_request: Rc<dyn ReadRequest>,
    ) -> Result<(), Value> {
        // 1. Assert: controller.[[queueTotalSize]] > 0.
        // 2. Let entry be controller.[[queue]][0].
        // 3. Remove entry from controller.[[queue]].
        let Some(entry) = controller.queue.borrow_mut().pop_front() else {
            return Ok(());
        };
        // 4. Set controller.[[queueTotalSize]] to controller.[[queueTotalSize]]
        //    − entry's byte length.
        controller
            .queue_total_size
            .set(controller.queue_total_size.get() - entry.byte_length as f64);
        // 5. Perform ! ReadableByteStreamControllerHandleQueueDrain(controller).
        Self::HandleQueueDrain(i, controller);
        // 6. Let view be ! Construct(%Uint8Array%, « entry's buffer, entry's
        //    byte offset, entry's byte length »).
        let view = controller.array_buffers.NewView(
            i,
            "Uint8Array",
            &entry.buffer,
            entry.byte_offset,
            entry.byte_length,
        )?;
        // 7. Perform readRequest's chunk steps, given view.
        read_request.ChunkSteps(i, view);
        Ok(())
    }

    /// ReadableByteStreamControllerGetBYOBRequest.
    pub(super) fn GetBYOBRequest(
        i: &dyn ScriptInvocation,
        controller: &Rc<Self>,
    ) -> Result<Option<Rc<ReadableStreamBYOBRequest>>, Value> {
        // 1. If controller.[[byobRequest]] is null and
        //    controller.[[pendingPullIntos]] is not empty,
        if controller.byob_request.borrow().is_none() {
            if let Some(first_descriptor) = controller.FirstPendingPullInto() {
                // a. Let firstDescriptor be controller.[[pendingPullIntos]][0].
                // b. Let view be ! Construct(%Uint8Array%, « firstDescriptor's
                //    buffer, firstDescriptor's byte offset + bytes filled,
                //    firstDescriptor's byte length − bytes filled »).
                let bytes_filled = first_descriptor.bytes_filled.get();
                let view = controller.array_buffers.NewView(
                    i,
                    "Uint8Array",
                    &first_descriptor.Buffer(),
                    first_descriptor.byte_offset + bytes_filled,
                    first_descriptor.byte_length - bytes_filled,
                )?;
                // c. Let byobRequest be a new ReadableStreamBYOBRequest.
                // d-e. Set byobRequest.[[controller]] to controller and
                //      byobRequest.[[view]] to view.
                // f. Set controller.[[byobRequest]] to byobRequest.
                *controller.byob_request.borrow_mut() =
                    Some(ReadableStreamBYOBRequest::new(controller, view));
            }
        }
        // 2. Return controller.[[byobRequest]].
        Ok(controller.byob_request.borrow().clone())
    }

    /// ReadableByteStreamControllerGetDesiredSize.
    pub(super) fn GetDesiredSize(&self) -> Option<f64> {
        match self.State() {
            // 3. If state is "errored", return null.
            State::Errored => None,
            // 4. If state is "closed", return 0.
            State::Closed => Some(0.0),
            // 5. Return controller.[[strategyHWM]] − controller.[[queueTotalSize]].
            State::Readable => Some(self.strategy_high_water_mark.get() - self.queue_total_size.get()),
        }
    }

    /// ReadableByteStreamControllerHandleQueueDrain.
    fn HandleQueueDrain(i: &dyn ScriptInvocation, controller: &Rc<Self>) {
        // 1. Assert: controller.[[stream]].[[state]] is "readable".
        // 2. If controller.[[queueTotalSize]] is 0 and
        //    controller.[[closeRequested]] is true,
        if controller.queue_total_size.get() == 0.0 && controller.close_requested.get() {
            // a. Perform ! ReadableByteStreamControllerClearAlgorithms(controller).
            Self::ClearAlgorithms(controller);
            // b. Perform ! ReadableStreamClose(controller.[[stream]]).
            if let Some(stream) = controller.Stream() {
                readable_stream::Close(i, &stream);
            }
        } else {
            // 3. Otherwise, perform ! ReadableByteStreamControllerCallPullIfNeeded.
            Self::CallPullIfNeeded(i, controller);
        }
    }

    /// ReadableByteStreamControllerInvalidateBYOBRequest.
    fn InvalidateBYOBRequest(controller: &Self) {
        // 1. If controller.[[byobRequest]] is null, return.
        let Some(request) = controller.byob_request.borrow_mut().take() else {
            return;
        };
        // 2. Set controller.[[byobRequest]].[[controller]] to undefined.
        // 3. Set controller.[[byobRequest]].[[view]] to null.
        // 4. Set controller.[[byobRequest]] to null.
        request.Invalidate();
    }

    /// ReadableByteStreamControllerProcessPullIntoDescriptorsUsingQueue.
    fn ProcessPullIntoDescriptorsUsingQueue(i: &dyn ScriptInvocation, controller: &Rc<Self>) -> Result<(), Value> {
        // 2. While controller.[[pendingPullIntos]] is not empty,
        while let Some(pull_into_descriptor) = controller.FirstPendingPullInto() {
            //  a. If controller.[[queueTotalSize]] is 0, return.
            if controller.queue_total_size.get() == 0.0 {
                return Ok(());
            }
            //  b. Let pullIntoDescriptor be controller.[[pendingPullIntos]][0].
            //  c. If ! ReadableByteStreamControllerFillPullIntoDescriptorFromQueue(
            //     controller, pullIntoDescriptor) is true,
            if Self::FillPullIntoDescriptorFromQueue(i, controller, &pull_into_descriptor)? {
                //  i. Perform ! ReadableByteStreamControllerShiftPendingPullInto.
                Self::ShiftPendingPullInto(controller);
                //  ii. Perform ! ReadableByteStreamControllerCommitPullIntoDescriptor(
                //      controller.[[stream]], pullIntoDescriptor).
                if let Some(stream) = controller.Stream() {
                    Self::CommitPullIntoDescriptor(i, controller, &stream, &pull_into_descriptor)?;
                }
            } else {
                // The queue could not fill the head descriptor: nothing
                // more to process.
                return Ok(());
            }
        }
        Ok(())
    }

    /// ReadableByteStreamControllerProcessReadRequestsUsingQueue.
    fn ProcessReadRequestsUsingQueue(i: &dyn ScriptInvocation, controller: &Rc<Self>) -> Result<(), Value> {
        // 1. Let reader be controller.[[stream]].[[reader]].
        let Some(reader) = controller.Stream().and_then(|stream| stream.Reader()) else {
            return Ok(());
        };
        // 3. While reader.[[readRequests]] is not empty,
        loop {
            //  a. If controller.[[queueTotalSize]] is 0, return.
            if controller.queue_total_size.get() == 0.0 {
                return Ok(());
            }
            //  b. Let readRequest be reader.[[readRequests]][0].
            //  c. Remove readRequest from reader.[[readRequests]].
            let Some(read_request) = reader.read_requests.borrow_mut().pop_front() else {
                return Ok(());
            };
            //  d. Perform ! ReadableByteStreamControllerFillReadRequestFromQueue(
            //     controller, readRequest).
            Self::FillReadRequestFromQueue(i, controller, read_request)?;
        }
    }

    /// ReadableByteStreamControllerPullInto. `view` is an ArrayBufferView
    /// with the facts `facts` (the reader checked them); `min` counts
    /// elements.
    pub(super) fn PullInto(
        i: &dyn ScriptInvocation,
        controller: &Rc<Self>,
        facts: super::array_buffer::ViewFacts,
        min: usize,
        read_into_request: Rc<dyn ReadIntoRequest>,
    ) {
        // 1. Let stream be controller.[[stream]].
        let Some(stream) = controller.Stream() else {
            return;
        };
        // 2. Let elementSize be 1.
        // 3. Let ctor be %DataView%.
        // 4. If view has a [[TypedArrayName]] internal slot, set elementSize
        //    to its element size and ctor to its constructor.
        let element_size = facts.element_size;
        // 5. Let minimumFill be min × elementSize.
        let minimum_fill = min * element_size;
        // 8. Let byteOffset be view.[[ByteOffset]].
        // 9. Let byteLength be view.[[ByteLength]].
        // 10. Let bufferResult be TransferArrayBuffer(view.[[ViewedArrayBuffer]]).
        let buffer = match controller.array_buffers.Transfer(i, &facts.buffer) {
            Ok(buffer) => buffer,
            // 11. If bufferResult is an abrupt completion,
            Err(e) => {
                //  a. Perform readIntoRequest's error steps, given
                //     bufferResult.[[Value]].
                read_into_request.ErrorSteps(i, e);
                //  b. Return.
                return;
            }
        };
        // 13. Let pullIntoDescriptor be a new pull-into descriptor.
        let pull_into_descriptor = Rc::new(PullIntoDescriptor {
            buffer: RefCell::new(buffer),
            buffer_byte_length: facts.buffer_byte_length,
            byte_offset: facts.byte_offset,
            byte_length: facts.byte_length,
            bytes_filled: Cell::new(0),
            minimum_fill,
            element_size,
            view_constructor: facts.constructor,
            reader_type: Cell::new(ReaderType::BYOB),
        });
        // 14. If controller.[[pendingPullIntos]] is not empty,
        if controller.HasPendingPullIntos() {
            //  a. Append pullIntoDescriptor to controller.[[pendingPullIntos]].
            controller.pending_pull_intos.borrow_mut().push_back(pull_into_descriptor);
            //  b. Perform ! ReadableStreamAddReadIntoRequest(stream, readIntoRequest).
            readable_stream::AddReadIntoRequest(&stream, read_into_request);
            //  c. Return.
            return;
        }
        // 15. If stream.[[state]] is "closed",
        if stream.state.get() == State::Closed {
            //  a. Let emptyView be ! Construct(ctor, « pullIntoDescriptor's
            //     buffer, pullIntoDescriptor's byte offset, 0 »).
            match controller.array_buffers.NewView(
                i,
                &pull_into_descriptor.view_constructor,
                &pull_into_descriptor.Buffer(),
                pull_into_descriptor.byte_offset,
                0,
            ) {
                //  b. Perform readIntoRequest's close steps, given emptyView.
                Ok(empty_view) => read_into_request.CloseSteps(i, empty_view),
                Err(e) => read_into_request.ErrorSteps(i, e),
            }
            //  c. Return.
            return;
        }
        // 16. If controller.[[queueTotalSize]] > 0,
        if controller.queue_total_size.get() > 0.0 {
            //  a. If ! ReadableByteStreamControllerFillPullIntoDescriptorFromQueue(
            //     controller, pullIntoDescriptor) is true,
            match Self::FillPullIntoDescriptorFromQueue(i, controller, &pull_into_descriptor) {
                Ok(true) => {
                    //  i. Let filledView be ! ReadableByteStreamControllerConvertPullIntoDescriptor.
                    let filled_view = Self::ConvertPullIntoDescriptor(i, controller, &pull_into_descriptor);
                    //  ii. Perform ! ReadableByteStreamControllerHandleQueueDrain.
                    Self::HandleQueueDrain(i, controller);
                    //  iii. Perform readIntoRequest's chunk steps, given filledView.
                    match filled_view {
                        Ok(filled_view) => read_into_request.ChunkSteps(i, filled_view),
                        Err(e) => read_into_request.ErrorSteps(i, e),
                    }
                    //  iv. Return.
                    return;
                }
                Ok(false) => {}
                Err(e) => {
                    read_into_request.ErrorSteps(i, e);
                    return;
                }
            }
            //  b. If controller.[[closeRequested]] is true,
            if controller.close_requested.get() {
                //  i. Let e be a TypeError exception.
                let e = i.TypeError(&Units("Insufficient bytes to fill elements in the given buffer"));
                //  ii. Perform ! ReadableByteStreamControllerError(controller, e).
                Self::Error(i, controller, e.clone());
                //  iii. Perform readIntoRequest's error steps, given e.
                read_into_request.ErrorSteps(i, e);
                //  iv. Return.
                return;
            }
        }
        // 17. Append pullIntoDescriptor to controller.[[pendingPullIntos]].
        controller.pending_pull_intos.borrow_mut().push_back(pull_into_descriptor);
        // 18. Perform ! ReadableStreamAddReadIntoRequest(stream, readIntoRequest).
        readable_stream::AddReadIntoRequest(&stream, read_into_request);
        // 19. Perform ! ReadableByteStreamControllerCallPullIfNeeded(controller).
        Self::CallPullIfNeeded(i, controller);
    }

    /// ReadableByteStreamControllerRespond.
    pub(super) fn Respond(i: &dyn ScriptInvocation, controller: &Rc<Self>, bytes_written: usize) -> Result<(), Value> {
        // 1. Assert: controller.[[pendingPullIntos]] is not empty.
        let Some(first_descriptor) = controller.FirstPendingPullInto() else {
            return Ok(());
        };
        // 2. Let firstDescriptor be controller.[[pendingPullIntos]][0].
        // 3. Let state be controller.[[stream]].[[state]].
        // 4. If state is "closed",
        if controller.State() == State::Closed {
            //  a. If bytesWritten is not 0, throw a TypeError exception.
            if bytes_written != 0 {
                return Err(i.TypeError(&Units(
                    "bytesWritten must be 0 when calling respond() on a closed stream",
                )));
            }
        } else {
            // 5. Otherwise,
            //  b. If bytesWritten is 0, throw a TypeError exception.
            if bytes_written == 0 {
                return Err(i.TypeError(&Units(
                    "bytesWritten must be greater than 0 when calling respond() on a readable stream",
                )));
            }
            //  c. If firstDescriptor's bytes filled + bytesWritten >
            //     firstDescriptor's byte length, throw a RangeError exception.
            if first_descriptor.bytes_filled.get() + bytes_written > first_descriptor.byte_length {
                return Err(i.RangeError(&Units("bytesWritten out of range")));
            }
        }
        // 6. Set firstDescriptor's buffer to ! TransferArrayBuffer(
        //    firstDescriptor's buffer).
        let transferred = controller.array_buffers.Transfer(i, &first_descriptor.Buffer())?;
        *first_descriptor.buffer.borrow_mut() = transferred;
        // 7. Perform ? ReadableByteStreamControllerRespondInternal(controller,
        //    bytesWritten).
        Self::RespondInternal(i, controller, bytes_written)
    }

    /// ReadableByteStreamControllerRespondInClosedState.
    fn RespondInClosedState(
        i: &dyn ScriptInvocation,
        controller: &Rc<Self>,
        first_descriptor: &PullIntoDescriptor,
    ) -> Result<(), Value> {
        // 2. If firstDescriptor's reader type is "none", perform !
        //    ReadableByteStreamControllerShiftPendingPullInto(controller).
        if first_descriptor.reader_type.get() == ReaderType::None {
            Self::ShiftPendingPullInto(controller);
        }
        // 3. Let stream be controller.[[stream]].
        let Some(stream) = controller.Stream() else {
            return Ok(());
        };
        // 4. If ! ReadableStreamHasBYOBReader(stream) is true,
        if stream.HasBYOBReader() {
            //  a. While ! ReadableStreamGetNumReadIntoRequests(stream) > 0,
            while readable_stream::GetNumReadIntoRequests(&stream) > 0 {
                //  i. Let pullIntoDescriptor be ! ReadableByteStreamControllerShiftPendingPullInto.
                let Some(pull_into_descriptor) = Self::ShiftPendingPullInto(controller) else {
                    break;
                };
                //  ii. Perform ! ReadableByteStreamControllerCommitPullIntoDescriptor(
                //      stream, pullIntoDescriptor).
                Self::CommitPullIntoDescriptor(i, controller, &stream, &pull_into_descriptor)?;
            }
        }
        Ok(())
    }

    /// ReadableByteStreamControllerRespondInReadableState.
    fn RespondInReadableState(
        i: &dyn ScriptInvocation,
        controller: &Rc<Self>,
        bytes_written: usize,
        pull_into_descriptor: &Rc<PullIntoDescriptor>,
    ) -> Result<(), Value> {
        // 2. Perform ! ReadableByteStreamControllerFillHeadPullIntoDescriptor(
        //    controller, bytesWritten, pullIntoDescriptor).
        Self::FillHeadPullIntoDescriptor(bytes_written, pull_into_descriptor);
        // 3. If pullIntoDescriptor's reader type is "none",
        if pull_into_descriptor.reader_type.get() == ReaderType::None {
            //  a. Perform ? ReadableByteStreamControllerEnqueueDetachedPullIntoToQueue.
            Self::EnqueueDetachedPullIntoToQueue(i, controller, pull_into_descriptor)?;
            //  b. Perform ! ReadableByteStreamControllerProcessPullIntoDescriptorsUsingQueue.
            Self::ProcessPullIntoDescriptorsUsingQueue(i, controller)?;
            //  c. Return.
            return Ok(());
        }
        // 4. If pullIntoDescriptor's bytes filled < pullIntoDescriptor's
        //    minimum fill, return.
        if pull_into_descriptor.bytes_filled.get() < pull_into_descriptor.minimum_fill {
            return Ok(());
        }
        // 5. Perform ! ReadableByteStreamControllerShiftPendingPullInto(controller).
        Self::ShiftPendingPullInto(controller);
        // 6. Let remainderSize be the remainder after dividing
        //    pullIntoDescriptor's bytes filled by its element size.
        let remainder_size = pull_into_descriptor.bytes_filled.get() % pull_into_descriptor.element_size;
        // 7. If remainderSize > 0,
        if remainder_size > 0 {
            //  a. Let end be pullIntoDescriptor's byte offset + bytes filled.
            let end = pull_into_descriptor.byte_offset + pull_into_descriptor.bytes_filled.get();
            //  b. Perform ? ReadableByteStreamControllerEnqueueClonedChunkToQueue(
            //     controller, pullIntoDescriptor's buffer, end − remainderSize,
            //     remainderSize).
            Self::EnqueueClonedChunkToQueue(
                i,
                controller,
                &pull_into_descriptor.Buffer(),
                end - remainder_size,
                remainder_size,
            )?;
        }
        // 8. Set pullIntoDescriptor's bytes filled to bytes filled − remainderSize.
        pull_into_descriptor
            .bytes_filled
            .set(pull_into_descriptor.bytes_filled.get() - remainder_size);
        // 9. Perform ! ReadableByteStreamControllerCommitPullIntoDescriptor(
        //    controller.[[stream]], pullIntoDescriptor).
        if let Some(stream) = controller.Stream() {
            Self::CommitPullIntoDescriptor(i, controller, &stream, pull_into_descriptor)?;
        }
        // 10. Perform ! ReadableByteStreamControllerProcessPullIntoDescriptorsUsingQueue.
        Self::ProcessPullIntoDescriptorsUsingQueue(i, controller)
    }

    /// ReadableByteStreamControllerRespondInternal.
    fn RespondInternal(i: &dyn ScriptInvocation, controller: &Rc<Self>, bytes_written: usize) -> Result<(), Value> {
        // 1. Let firstDescriptor be controller.[[pendingPullIntos]][0].
        let Some(first_descriptor) = controller.FirstPendingPullInto() else {
            return Ok(());
        };
        // 3. Perform ! ReadableByteStreamControllerInvalidateBYOBRequest.
        Self::InvalidateBYOBRequest(controller);
        // 4. Let state be controller.[[stream]].[[state]].
        if controller.State() == State::Closed {
            // 5. If state is "closed",
            //  b. Perform ! ReadableByteStreamControllerRespondInClosedState.
            Self::RespondInClosedState(i, controller, &first_descriptor)?;
        } else {
            // 6. Otherwise,
            //  b. Perform ? ReadableByteStreamControllerRespondInReadableState.
            Self::RespondInReadableState(i, controller, bytes_written, &first_descriptor)?;
        }
        // 7. Perform ! ReadableByteStreamControllerCallPullIfNeeded(controller).
        Self::CallPullIfNeeded(i, controller);
        Ok(())
    }

    /// ReadableByteStreamControllerRespondWithNewView.
    pub(super) fn RespondWithNewView(i: &dyn ScriptInvocation, controller: &Rc<Self>, view: &Value) -> Result<(), Value> {
        let Some(facts) = controller.array_buffers.View(i, view)? else {
            return Err(i.TypeError(&Units("The provided value is not of type 'ArrayBufferView'.")));
        };
        // 1. Assert: controller.[[pendingPullIntos]] is not empty.
        // 2. Assert: ! IsDetachedBuffer(view.[[ViewedArrayBuffer]]) is false.
        let Some(first_descriptor) = controller.FirstPendingPullInto() else {
            return Ok(());
        };
        // 3. Let firstDescriptor be controller.[[pendingPullIntos]][0].
        // 4. Let state be controller.[[stream]].[[state]].
        if controller.State() == State::Closed {
            // 5. If state is "closed",
            //  a. If view.[[ByteLength]] is not 0, throw a TypeError exception.
            if facts.byte_length != 0 {
                return Err(i.TypeError(&Units(
                    "The view's length must be 0 when calling respondWithNewView() on a closed stream",
                )));
            }
        } else if facts.byte_length == 0 {
            // 6. Otherwise,
            //  b. If view.[[ByteLength]] is 0, throw a TypeError exception.
            return Err(i.TypeError(&Units(
                "The view's length must be greater than 0 when calling respondWithNewView() on a readable stream",
            )));
        }
        // 7. If firstDescriptor's byte offset + bytes filled is not
        //    view.[[ByteOffset]], throw a RangeError exception.
        if first_descriptor.byte_offset + first_descriptor.bytes_filled.get() != facts.byte_offset {
            return Err(i.RangeError(&Units(
                "The region specified by view does not match byobRequest",
            )));
        }
        // 8. If firstDescriptor's buffer byte length is not
        //    view.[[ViewedArrayBuffer]].[[ByteLength]], throw a RangeError.
        if first_descriptor.buffer_byte_length != facts.buffer_byte_length {
            return Err(i.RangeError(&Units(
                "The buffer of view has different capacity than byobRequest",
            )));
        }
        // 9. If firstDescriptor's bytes filled + view.[[ByteLength]] >
        //    firstDescriptor's byte length, throw a RangeError exception.
        if first_descriptor.bytes_filled.get() + facts.byte_length > first_descriptor.byte_length {
            return Err(i.RangeError(&Units(
                "The region specified by view is larger than byobRequest",
            )));
        }
        // 10. Let viewByteLength be view.[[ByteLength]].
        let view_byte_length = facts.byte_length;
        // 11. Set firstDescriptor's buffer to ? TransferArrayBuffer(
        //     view.[[ViewedArrayBuffer]]).
        let transferred = controller.array_buffers.Transfer(i, &facts.buffer)?;
        *first_descriptor.buffer.borrow_mut() = transferred;
        // 12. Perform ? ReadableByteStreamControllerRespondInternal(controller,
        //     viewByteLength).
        Self::RespondInternal(i, controller, view_byte_length)
    }

    /// ReadableByteStreamControllerShiftPendingPullInto.
    fn ShiftPendingPullInto(controller: &Self) -> Option<Rc<PullIntoDescriptor>> {
        // 1. Assert: controller.[[byobRequest]] is null.
        // 2. Let descriptor be controller.[[pendingPullIntos]][0].
        // 3. Remove descriptor from controller.[[pendingPullIntos]].
        // 4. Return descriptor.
        controller.pending_pull_intos.borrow_mut().pop_front()
    }

    /// ReadableByteStreamControllerShouldCallPull.
    fn ShouldCallPull(controller: &Self) -> bool {
        // 1. Let stream be controller.[[stream]].
        let Some(stream) = controller.Stream() else {
            return false;
        };
        // 2. If stream.[[state]] is not "readable", return false.
        if stream.state.get() != State::Readable {
            return false;
        }
        // 3. If controller.[[closeRequested]] is true, return false.
        if controller.close_requested.get() {
            return false;
        }
        // 4. If controller.[[started]] is false, return false.
        if !controller.started.get() {
            return false;
        }
        // 5. If ! ReadableStreamHasDefaultReader(stream) is true and !
        //    ReadableStreamGetNumReadRequests(stream) > 0, return true.
        if stream.HasDefaultReader() && readable_stream::GetNumReadRequests(&stream) > 0 {
            return true;
        }
        // 6. If ! ReadableStreamHasBYOBReader(stream) is true and !
        //    ReadableStreamGetNumReadIntoRequests(stream) > 0, return true.
        if stream.HasBYOBReader() && readable_stream::GetNumReadIntoRequests(&stream) > 0 {
            return true;
        }
        // 7. Let desiredSize be ! ReadableByteStreamControllerGetDesiredSize.
        // 9. If desiredSize > 0, return true.
        // 10. Return false.
        controller.GetDesiredSize().is_some_and(|desired_size| desired_size > 0.0)
    }

    /// [[CancelSteps]] (readable_byte_stream_controller.cc CancelSteps).
    pub(super) fn CancelSteps(i: &dyn ScriptInvocation, controller: &Rc<Self>, reason: Value) -> Option<ScriptPromise> {
        // 1. Perform ! ReadableByteStreamControllerClearPendingPullIntos(this).
        Self::ClearPendingPullIntos(controller);
        // 2. Perform ! ResetQueue(this).
        controller.queue.borrow_mut().clear();
        controller.queue_total_size.set(0.0);
        // 3. Let result be the result of performing this.[[cancelAlgorithm]],
        //    passing in reason.
        let algorithm = controller.cancel_algorithm.borrow().clone();
        let result = match algorithm {
            Some(algorithm) => algorithm.Run(i, &[reason]),
            None => ToResolvedUndefinedPromise(i),
        };
        // 4. Perform ! ReadableByteStreamControllerClearAlgorithms(this).
        Self::ClearAlgorithms(controller);
        // 5. Return result.
        result
    }

    /// [[PullSteps]] (readable_byte_stream_controller.cc PullSteps).
    pub(super) fn PullSteps(i: &dyn ScriptInvocation, controller: &Rc<Self>, read_request: Rc<dyn ReadRequest>) {
        // 1. Let stream be this.[[stream]].
        let Some(stream) = controller.Stream() else {
            return;
        };
        // 2. Assert: ! ReadableStreamHasDefaultReader(stream) is true.
        // 3. If this.[[queueTotalSize]] > 0,
        if controller.queue_total_size.get() > 0.0 {
            //  a. Assert: ! ReadableStreamGetNumReadRequests(stream) is 0.
            //  b. Perform ! ReadableByteStreamControllerFillReadRequestFromQueue(
            //     this, readRequest).
            if let Err(e) = Self::FillReadRequestFromQueue(i, controller, read_request.clone()) {
                read_request.ErrorSteps(i, e);
            }
            //  c. Return.
            return;
        }
        // 4. Let autoAllocateChunkSize be this.[[autoAllocateChunkSize]].
        let auto_allocate_chunk_size = controller.auto_allocate_chunk_size.get();
        // 5. If autoAllocateChunkSize is not undefined,
        if auto_allocate_chunk_size != 0 {
            //  a. Let buffer be Construct(%ArrayBuffer%, « autoAllocateChunkSize »).
            let buffer = match controller.array_buffers.NewBuffer(i, auto_allocate_chunk_size) {
                Ok(buffer) => buffer,
                //  b. If buffer is an abrupt completion,
                Err(e) => {
                    //  i. Perform readRequest's error steps, given buffer.[[Value]].
                    read_request.ErrorSteps(i, e);
                    //  ii. Return.
                    return;
                }
            };
            //  c. Let pullIntoDescriptor be a new pull-into descriptor with
            //     buffer, buffer byte length autoAllocateChunkSize, byte
            //     offset 0, byte length autoAllocateChunkSize, bytes filled 0,
            //     minimum fill 1, element size 1, view constructor
            //     %Uint8Array%, and reader type "default".
            //  d. Append pullIntoDescriptor to this.[[pendingPullIntos]].
            controller.pending_pull_intos.borrow_mut().push_back(Rc::new(PullIntoDescriptor {
                buffer: RefCell::new(buffer),
                buffer_byte_length: auto_allocate_chunk_size,
                byte_offset: 0,
                byte_length: auto_allocate_chunk_size,
                bytes_filled: Cell::new(0),
                minimum_fill: 1,
                element_size: 1,
                view_constructor: "Uint8Array".into(),
                reader_type: Cell::new(ReaderType::Default),
            }));
        }
        // 6. Perform ! ReadableStreamAddReadRequest(stream, readRequest).
        readable_stream::AddReadRequest(&stream, read_request);
        // 7. Perform ! ReadableByteStreamControllerCallPullIfNeeded(this).
        Self::CallPullIfNeeded(i, controller);
    }

    /// [[ReleaseSteps]] (readable_byte_stream_controller.cc ReleaseSteps).
    pub(super) fn ReleaseSteps(controller: &Self) {
        // 1. If this.[[pendingPullIntos]] is not empty,
        let mut pending_pull_intos = controller.pending_pull_intos.borrow_mut();
        if let Some(first_pending_pull_into) = pending_pull_intos.front().cloned() {
            //  a. Let firstPendingPullInto be this.[[pendingPullIntos]][0].
            //  b. Set firstPendingPullInto's reader type to "none".
            first_pending_pull_into.reader_type.set(ReaderType::None);
            //  c. Set this.[[pendingPullIntos]] to the list «
            //     firstPendingPullInto ».
            pending_pull_intos.clear();
            pending_pull_intos.push_back(first_pending_pull_into);
        }
    }

    /// SetUpReadableByteStreamController. `Err` is the exception the start
    /// algorithm threw.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn SetUp(
        i: &dyn ScriptInvocation,
        stream: &Rc<ReadableStream>,
        controller: &Rc<Self>,
        start_algorithm: StreamStartAlgorithm,
        pull_algorithm: StreamAlgorithm,
        cancel_algorithm: StreamAlgorithm,
        high_water_mark: f64,
        auto_allocate_chunk_size: usize,
    ) -> Result<(), Value> {
        // 1. Assert: stream.[[controller]] is undefined.
        // 3. Set controller.[[stream]] to stream.
        *controller.controlled_readable_stream.borrow_mut() = Rc::downgrade(stream);
        // 4-5. [[pullAgain]] and [[pulling]] are false.
        // 6. Set controller.[[byobRequest]] to null.
        // 7. Perform ! ResetQueue(controller).
        // 8-9. [[closeRequested]] and [[started]] are false.
        // 10. Set controller.[[strategyHWM]] to highWaterMark.
        controller.strategy_high_water_mark.set(high_water_mark);
        // 11. Set controller.[[pullAlgorithm]] to pullAlgorithm.
        *controller.pull_algorithm.borrow_mut() = Some(pull_algorithm);
        // 12. Set controller.[[cancelAlgorithm]] to cancelAlgorithm.
        *controller.cancel_algorithm.borrow_mut() = Some(cancel_algorithm);
        // 13. Set controller.[[autoAllocateChunkSize]] to autoAllocateChunkSize.
        controller.auto_allocate_chunk_size.set(auto_allocate_chunk_size);
        // 14. Set controller.[[pendingPullIntos]] to a new empty list.
        // 15. Set stream.[[controller]] to controller.
        *stream.readable_stream_controller.borrow_mut() =
            Some(ReadableStreamController::Byte(controller.clone()));
        // 16. Let startResult be the result of performing startAlgorithm.
        // 17. Let startPromise be a promise resolved with startResult.
        let start_promise = start_algorithm.Run(i)?;
        // 18-19. Upon fulfillment / rejection of startPromise.
        let _ = i.PerformPromiseThen(
            &start_promise,
            Rc::new(ControllerReactionFunction {
                controller: controller.clone(),
                reaction: ControllerReaction::StartFulfilled,
            }),
            Rc::new(ControllerReactionFunction {
                controller: controller.clone(),
                reaction: ControllerReaction::StartRejected,
            }),
        );
        Ok(())
    }

    /// SetUpReadableByteStreamControllerFromUnderlyingSource.
    pub(super) fn SetUpFromUnderlyingSource(
        i: &dyn ScriptInvocation,
        stream: &Rc<ReadableStream>,
        underlying_source: &Value,
        high_water_mark: f64,
        array_buffers: ArrayBuffers,
    ) -> Result<(), Value> {
        // 1. Let controller be a new ReadableByteStreamController.
        let controller = Self::new(array_buffers);
        let controller_value = i.NativeObjectValue(controller.clone());
        // 5. If underlyingSourceDict["start"] exists, set startAlgorithm to an
        //    algorithm which returns the result of invoking it with «
        //    controller » and callback this value underlyingSource.
        let start_algorithm = StreamStartAlgorithm::JavaScript {
            recv: underlying_source.clone(),
            method_name_for_error: "underlyingSource.start",
            controller: controller_value.clone(),
        };
        // 6. pull, with « controller ».
        let pull_algorithm = CreateAlgorithmFromUnderlyingMethod(
            i,
            underlying_source,
            "pull",
            "underlyingSource.pull",
            controller_value.clone(),
        )?;
        // 7. cancel, with « reason ».
        let cancel_algorithm = CreateAlgorithmFromUnderlyingMethod(
            i,
            underlying_source,
            "cancel",
            "underlyingSource.cancel",
            controller_value,
        )?;
        // 8. Let autoAllocateChunkSize be
        //    underlyingSourceDict["autoAllocateChunkSize"], if it exists.
        let auto_allocate = i.Get(underlying_source, "autoAllocateChunkSize")?;
        let auto_allocate_chunk_size = if i.IsUndefined(&auto_allocate) {
            0
        } else {
            // [EnforceRange] unsigned long long.
            let number = i.ToNumber(&auto_allocate)?;
            if !number.is_finite() || number < 0.0 || number.trunc() > 9007199254740991.0 {
                return Err(i.TypeError(&Units(
                    "Failed to read the 'autoAllocateChunkSize' property from 'UnderlyingSource': Value is outside the 'unsigned long long' value range.",
                )));
            }
            // 9. If autoAllocateChunkSize is 0, then throw a TypeError
            //    exception.
            if number.trunc() == 0.0 {
                return Err(i.TypeError(&Units("autoAllocateChunkSize cannot be 0")));
            }
            number.trunc() as usize
        };
        // 10. Perform ? SetUpReadableByteStreamController(stream, controller,
        //     startAlgorithm, pullAlgorithm, cancelAlgorithm, highWaterMark,
        //     autoAllocateChunkSize).
        Self::SetUp(
            i,
            stream,
            &controller,
            start_algorithm,
            pull_algorithm,
            cancel_algorithm,
            high_water_mark,
            auto_allocate_chunk_size,
        )
    }
}

