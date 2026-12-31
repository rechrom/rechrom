//! ReadableStreamDefaultController (Blink core/streams/
//! readable_stream_default_controller.cc / .h and queue_with_sizes.cc at
//! 6c1d401f): the queue with sizes, the pull scheduling (ShouldCallPull,
//! CallPullIfNeeded with [[pulling]] / [[pullAgain]]), close, enqueue,
//! error and the controller's cancel / pull steps.

use super::miscellaneous_operations::{
    CreateAlgorithmFromUnderlyingMethod, StrategySizeAlgorithm, StreamAlgorithm,
    StreamStartAlgorithm, ToResolvedUndefinedPromise,
};
use super::readable_stream::{self, ReadableStream, State};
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

/// QueueWithSizes (queue_with_sizes.cc): the controller's [[queue]] and
/// [[queueTotalSize]].
#[derive(Default)]
struct QueueWithSizes {
    queue: VecDeque<(Value, f64)>,
    queue_total_size: f64,
}

impl QueueWithSizes {
    fn IsEmpty(&self) -> bool {
        self.queue.is_empty()
    }
    fn TotalSize(&self) -> f64 {
        self.queue_total_size
    }
    /// QueueWithSizes::DequeueValue (queue_with_sizes.cc:44-67).
    fn DequeueValue(&mut self) -> Option<Value> {
        // 3. Let pair be the first element of container.[[queue]].
        // 4. Remove pair from container.[[queue]].
        let (value, size) = self.queue.pop_front()?;
        // 5. Set container.[[queueTotalSize]] to container.[[queueTotalSize]]
        //    − pair.[[size]].
        self.queue_total_size -= size;
        // 6. If container.[[queueTotalSize]] < 0, set it to 0 (rounding).
        if self.queue_total_size < 0.0 {
            self.queue_total_size = 0.0;
        }
        // 7. Return pair.[[value]].
        Some(value)
    }
    /// QueueWithSizes::EnqueueValueWithSize (queue_with_sizes.cc:69-89):
    /// `false` when the size is not a finite non-negative number (the
    /// caller throws the RangeError).
    fn EnqueueValueWithSize(&mut self, value: Value, size: f64) -> bool {
        // 3. If ! IsFiniteNonNegativeNumber(size) is false, throw a
        //    RangeError exception.
        if !(size.is_finite() && size >= 0.0) {
            return false;
        }
        // 4. Append Record {[[value]]: value, [[size]]: size}.
        self.queue.push_back((value, size));
        // 5. Set container.[[queueTotalSize]] to + size.
        self.queue_total_size += size;
        true
    }
    /// QueueWithSizes::ResetQueue (queue_with_sizes.cc:103-110).
    fn ResetQueue(&mut self) {
        self.queue.clear();
        self.queue_total_size = 0.0;
    }
}

/// ReadableStreamDefaultController (readable_stream_default_controller.h).
/// Its stream is reached through a weak back pointer: the stream owns the
/// controller, and the controller's Trace edge to the stream keeps the
/// stream's wrapper (and so the stream) alive as Blink's Member does.
pub struct ReadableStreamDefaultController {
    controlled_readable_stream: RefCell<Weak<ReadableStream>>,
    queue: RefCell<QueueWithSizes>,
    is_close_requested: Cell<bool>,
    is_pulling: Cell<bool>,
    will_pull_again: Cell<bool>,
    is_started: Cell<bool>,
    strategy_high_water_mark: Cell<f64>,
    strategy_size_algorithm: RefCell<Option<StrategySizeAlgorithm>>,
    pull_algorithm: RefCell<Option<StreamAlgorithm>>,
    cancel_algorithm: RefCell<Option<StreamAlgorithm>>,
}

impl ScriptNativeObject for ReadableStreamDefaultController {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "ReadableStreamDefaultController"
    }
    // ReadableStreamDefaultController::Trace
    // (readable_stream_default_controller.cc:322-331).
    // The algorithms, set once by SetUp and cleared together by
    // ClearAlgorithms, come before the queue, which grows and shrinks with
    // every enqueue and read: the wrapper store numbers trace slots in
    // visiting order, so the long-lived values keep their slots while the
    // queue churns behind them.
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        if let Some(algorithm) = &*self.pull_algorithm.borrow() {
            algorithm.VisitScriptValues(visit);
        }
        if let Some(algorithm) = &*self.cancel_algorithm.borrow() {
            algorithm.VisitScriptValues(visit);
        }
        if let Some(algorithm) = &*self.strategy_size_algorithm.borrow() {
            algorithm.VisitScriptValues(visit);
        }
        for (chunk, _) in &self.queue.borrow().queue {
            visit(chunk.clone());
        }
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Some(stream) = self.Stream() {
            visit(stream);
        }
        // A native pull / cancel algorithm's Members (a TransformStream's
        // readable side holds its TransformStream).
        for algorithm in [&self.pull_algorithm, &self.cancel_algorithm] {
            if let Some(algorithm) = &*algorithm.borrow() {
                algorithm.VisitNativeObjects(visit);
            }
        }
    }
}

/// The start / pull promise reactions (readable_stream_default_controller.cc
/// ResolveFunction / RejectFunction at 539-588 and
/// CallPullIfNeededResolveFunction / CallPullIfNeededRejectFunction at
/// 22-75). Each keeps its controller (a Member in Blink) as a capture.
enum ControllerReaction {
    StartFulfilled,
    StartRejected,
    PullFulfilled,
    PullRejected,
}

struct ControllerReactionFunction {
    controller: Rc<ReadableStreamDefaultController>,
    reaction: ControllerReaction,
}

impl PromiseReaction for ControllerReactionFunction {
    fn React(&self, i: &dyn ScriptInvocation, value: Value) {
        let controller = &self.controller;
        match self.reaction {
            ControllerReaction::StartFulfilled => {
                // 11. Upon fulfillment of startPromise,
                //   a. Set controller.[[started]] to true.
                controller.is_started.set(true);
                //   b-c. Assert: [[pulling]] and [[pullAgain]] are false.
                //   d. Perform ! ReadableStreamDefaultControllerCallPullIfNeeded.
                ReadableStreamDefaultController::CallPullIfNeeded(i, controller);
            }
            ControllerReaction::StartRejected => {
                // 12. Upon rejection of startPromise with reason r,
                //   a. Perform ! ReadableStreamDefaultControllerError(controller, r).
                ReadableStreamDefaultController::Error(i, controller, value);
            }
            ControllerReaction::PullFulfilled => {
                // 7. Upon fulfillment of pullPromise,
                //   a. Set controller.[[pulling]] to false.
                controller.is_pulling.set(false);
                //   b. If controller.[[pullAgain]] is true,
                if controller.will_pull_again.get() {
                    //  i. Set controller.[[pullAgain]] to false.
                    controller.will_pull_again.set(false);
                    //  ii. Perform ! ReadableStreamDefaultControllerCallPullIfNeeded.
                    ReadableStreamDefaultController::CallPullIfNeeded(i, controller);
                }
            }
            ControllerReaction::PullRejected => {
                // 8. Upon rejection of pullPromise with reason e,
                //   a. Perform ! ReadableStreamDefaultControllerError(controller, e).
                ReadableStreamDefaultController::Error(i, controller, value);
            }
        }
        // Publish the members the steps changed (the stream's Trace reaches
        // the controller and the reader).
        if let Some(stream) = controller.Stream() {
            i.TraceNativeObject(stream);
        }
    }
    fn Captures(&self) -> Vec<Rc<dyn ScriptNativeObject>> {
        vec![self.controller.clone() as Rc<dyn ScriptNativeObject>]
    }
}

impl ReadableStreamDefaultController {
    /// ReadableStreamDefaultController::ReadableStreamDefaultController
    /// (readable_stream_default_controller.cc:77-84).
    pub(super) fn new() -> Rc<Self> {
        Rc::new(Self {
            controlled_readable_stream: RefCell::new(Weak::new()),
            queue: RefCell::new(QueueWithSizes::default()),
            is_close_requested: Cell::new(false),
            is_pulling: Cell::new(false),
            will_pull_again: Cell::new(false),
            is_started: Cell::new(false),
            strategy_high_water_mark: Cell::new(0.0),
            strategy_size_algorithm: RefCell::new(None),
            pull_algorithm: RefCell::new(None),
            cancel_algorithm: RefCell::new(None),
        })
    }

    /// controller.[[controlledReadableStream]].
    pub(super) fn Stream(&self) -> Option<Rc<ReadableStream>> {
        self.controlled_readable_stream.borrow().upgrade()
    }

    /// The `close()` method (readable_stream_default_controller.cc:86-119).
    pub fn close(i: &dyn ScriptInvocation, controller: &Rc<Self>) -> Result<(), Value> {
        // 2. If ! ReadableStreamDefaultControllerCanCloseOrEnqueue(this) is
        //    false, throw a TypeError exception.
        if !Self::CanCloseOrEnqueue(controller) {
            let description = if controller.is_close_requested.get() {
                "Cannot close a readable stream that has already been requested to be closed"
            } else {
                // Blink reports "errored" for both the errored and the
                // closed state (readable_stream_default_controller.cc:101-107).
                "Cannot close an errored readable stream"
            };
            return Err(i.TypeError(&Units(description)));
        }
        // 3. Perform ! ReadableStreamDefaultControllerClose(this).
        Self::Close(i, controller);
        Ok(())
    }

    /// The `enqueue(chunk)` method (readable_stream_default_controller.cc:
    /// 121-142).
    pub fn enqueue(i: &dyn ScriptInvocation, controller: &Rc<Self>, chunk: Value) -> Result<(), Value> {
        // 2. If ! ReadableStreamDefaultControllerCanCloseOrEnqueue(this) is
        //    false, throw a TypeError exception.
        if !Self::CanCloseOrEnqueue(controller) {
            return Err(i.TypeError(&Units(Self::EnqueueExceptionMessage(controller))));
        }
        // 3. Return ? ReadableStreamDefaultControllerEnqueue(this, chunk).
        Self::Enqueue(i, controller, chunk)
    }

    /// The `error(e)` method (readable_stream_default_controller.cc:144-154).
    pub fn error(i: &dyn ScriptInvocation, controller: &Rc<Self>, e: Value) {
        // 2. Perform ! ReadableStreamDefaultControllerError(this, e).
        Self::Error(i, controller, e);
    }

    /// ReadableStreamDefaultControllerClose
    /// (readable_stream_default_controller.cc:156-178).
    pub fn Close(i: &dyn ScriptInvocation, controller: &Rc<Self>) {
        // 1. Let stream be controller.[[controlledReadableStream]].
        let Some(stream) = controller.Stream() else {
            return;
        };

        // 2. Assert: ! ReadableStreamDefaultControllerCanCloseOrEnqueue(
        //    controller) is true.
        debug_assert!(Self::CanCloseOrEnqueue(controller));

        // 3. Set controller.[[closeRequested]] to true.
        controller.is_close_requested.set(true);

        // 4. If controller.[[queue]] is empty,
        if controller.queue.borrow().IsEmpty() {
            // a. Perform ! ReadableStreamDefaultControllerClearAlgorithms.
            Self::ClearAlgorithms(controller);
            // b. Perform ! ReadableStreamClose(stream).
            readable_stream::Close(i, &stream);
        }
    }

    /// ReadableStreamDefaultControllerEnqueue
    /// (readable_stream_default_controller.cc:180-240): `Err` is the
    /// exception the size algorithm or the queue threw, after which the
    /// stream is errored.
    pub fn Enqueue(i: &dyn ScriptInvocation, controller: &Rc<Self>, chunk: Value) -> Result<(), Value> {
        // 1. If ! ReadableStreamDefaultControllerCanCloseOrEnqueue(controller)
        //    is false, return.
        if !Self::CanCloseOrEnqueue(controller) {
            return Ok(());
        }

        // 2. Let stream be controller.[[stream]].
        let Some(stream) = controller.Stream() else {
            return Ok(());
        };

        // 3. If ! IsReadableStreamLocked(stream) is true and !
        //    ReadableStreamGetNumReadRequests(stream) > 0, perform !
        //    ReadableStreamFulfillReadRequest(stream, chunk, false).
        if stream.IsLocked() && readable_stream::GetNumReadRequests(&stream) > 0 {
            readable_stream::FulfillReadRequest(i, &stream, chunk, false);
        } else {
            // 4. Otherwise,
            //   a. Let result be the result of performing controller.
            //      [[strategySizeAlgorithm]], passing in chunk.
            let size_algorithm = controller.strategy_size_algorithm.borrow().clone();
            let chunk_size = match size_algorithm {
                Some(algorithm) => algorithm.Run(i, &chunk),
                None => Ok(1.0),
            };
            let chunk_size = match chunk_size {
                Ok(size) => size,
                //   b. If result is an abrupt completion,
                Err(e) => {
                    //    i. Perform ! ReadableStreamDefaultControllerError(
                    //       controller, result.[[Value]]).
                    Self::Error(i, controller, e.clone());
                    //    ii. Return result.
                    return Err(e);
                }
            };

            //  c. Let chunkSize be result.[[Value]].
            //  d. Let enqueueResult be EnqueueValueWithSize(controller, chunk,
            //     chunkSize).
            let enqueued = controller
                .queue
                .borrow_mut()
                .EnqueueValueWithSize(chunk, chunk_size);

            //   e. If enqueueResult is an abrupt completion,
            if !enqueued {
                let e = i.RangeError(&Units(
                    "The return value of a queuing strategy's size function must be a finite, non-NaN, non-negative number",
                ));
                //    i. Perform ! ReadableStreamDefaultControllerError(
                //       controller, enqueueResult.[[Value]]).
                Self::Error(i, controller, e.clone());
                //    ii. Return enqueueResult.
                return Err(e);
            }
        }

        // 5. Perform ! ReadableStreamDefaultControllerCallPullIfNeeded(
        //    controller).
        Self::CallPullIfNeeded(i, controller);
        Ok(())
    }

    /// ReadableStreamDefaultControllerError
    /// (readable_stream_default_controller.cc:242-263).
    pub fn Error(i: &dyn ScriptInvocation, controller: &Rc<Self>, e: Value) {
        // 1. Let stream be controller.[[controlledReadableStream]].
        let Some(stream) = controller.Stream() else {
            return;
        };

        // 2. If stream.[[state]] is not "readable", return.
        if stream.state.get() != State::Readable {
            return;
        }

        // 3. Perform ! ResetQueue(controller).
        controller.queue.borrow_mut().ResetQueue();

        // 4. Perform ! ReadableStreamDefaultControllerClearAlgorithms(
        //    controller).
        Self::ClearAlgorithms(controller);

        // 5. Perform ! ReadableStreamError(stream, e).
        readable_stream::Error(i, &stream, e);
    }

    /// ReadableStreamDefaultControllerGetDesiredSize
    /// (readable_stream_default_controller.cc:267-282).
    pub fn GetDesiredSize(&self) -> Option<f64> {
        let state = self.Stream().map_or(State::Closed, |stream| stream.state.get());
        match state {
            // 3. If state is "errored", return null.
            State::Errored => None,
            // 4. If state is "closed", return 0.
            State::Closed => Some(0.0),
            // 5. Return controller.[[strategyHWM]] − controller.[[queueTotalSize]].
            State::Readable => {
                Some(self.strategy_high_water_mark.get() - self.queue.borrow().TotalSize())
            }
        }
    }

    /// ReadableStreamDefaultControllerCanCloseOrEnqueue
    /// (readable_stream_default_controller.cc:284-294).
    pub fn CanCloseOrEnqueue(controller: &Self) -> bool {
        // 1. Let state be controller.[[controlledReadableStream]].[[state]].
        let state = controller
            .Stream()
            .map_or(State::Closed, |stream| stream.state.get());
        // 2. If controller.[[closeRequested]] is false and state is
        //    "readable", return true.
        // 3. Otherwise, return false.
        !controller.is_close_requested.get() && state == State::Readable
    }

    /// ReadableStreamDefaultControllerHasBackpressure
    /// (readable_stream_default_controller.cc:296-303): the opposite of
    /// ShouldCallPull.
    #[cfg(rechrom_stream_pipes)]
    pub(super) fn HasBackpressure(controller: &Self) -> bool {
        !Self::ShouldCallPull(controller)
    }

    /// EnqueueExceptionMessage (readable_stream_default_controller.cc:305-320).
    pub(super) fn EnqueueExceptionMessage(controller: &Self) -> &'static str {
        if controller.is_close_requested.get() {
            return "Cannot enqueue a chunk into a readable stream that is closed or has been requested to be closed";
        }
        match controller.Stream().map(|stream| stream.state.get()) {
            Some(State::Errored) => "Cannot enqueue a chunk into an errored readable stream",
            _ => "Cannot enqueue a chunk into a closed readable stream",
        }
    }

    /// [[CancelSteps]] (readable_stream_default_controller.cc:337-354).
    pub(super) fn CancelSteps(
        i: &dyn ScriptInvocation,
        controller: &Rc<Self>,
        reason: Value,
    ) -> Option<ScriptPromise> {
        // 1. Perform ! ResetQueue(this).
        controller.queue.borrow_mut().ResetQueue();

        // 2. Let result be the result of performing this.[[cancelAlgorithm]],
        //    passing reason.
        let algorithm = controller.cancel_algorithm.borrow().clone();
        let result = match algorithm {
            Some(algorithm) => algorithm.Run(i, &[reason]),
            None => ToResolvedUndefinedPromise(i),
        };

        // 3. Perform ! ReadableStreamDefaultControllerClearAlgorithms(this).
        Self::ClearAlgorithms(controller);

        // 4. Return result.
        result
    }

    /// [[PullSteps]] (readable_stream_default_controller.cc:356-392).
    pub(super) fn PullSteps(
        i: &dyn ScriptInvocation,
        controller: &Rc<Self>,
        read_request: Rc<dyn ReadRequest>,
    ) {
        // 1. Let stream be this.[[stream]].
        let Some(stream) = controller.Stream() else {
            return;
        };

        // 2. If this.[[queue]] is not empty,
        let chunk = controller.queue.borrow_mut().DequeueValue();
        if let Some(chunk) = chunk {
            // The dequeued value is a local handle through Close or pull
            // callbacks and the read request (readable_stream_default_controller.cc:356-387,
            // PullSteps). It is no longer traced by the queue.
            let _keep_alive = i.KeepAlive(std::slice::from_ref(&chunk));
            // a. Let chunk be ! DequeueValue(this).
            // b. If this.[[closeRequested]] is true and this.[[queue]] is
            //    empty,
            if controller.is_close_requested.get() && controller.queue.borrow().IsEmpty() {
                //   i. Perform ! ReadableStreamDefaultControllerClearAlgorithms.
                Self::ClearAlgorithms(controller);
                //   ii. Perform ! ReadableStreamClose(stream).
                readable_stream::Close(i, &stream);
            } else {
                // c. Otherwise, perform !
                //    ReadableStreamDefaultControllerCallPullIfNeeded(this).
                Self::CallPullIfNeeded(i, controller);
            }
            // d. Perform readRequest's chunk steps, given chunk.
            read_request.ChunkSteps(i, chunk);
        } else {
            // 3. Otherwise,
            //   a. Perform ! ReadableStreamAddReadRequest(stream, readRequest).
            readable_stream::AddReadRequest(&stream, read_request);
            //   b. Perform ! ReadableStreamDefaultControllerCallPullIfNeeded.
            Self::CallPullIfNeeded(i, controller);
        }
    }

    /// ReadableStreamDefaultControllerCallPullIfNeeded
    /// (readable_stream_default_controller.cc:404-438).
    pub(super) fn CallPullIfNeeded(i: &dyn ScriptInvocation, controller: &Rc<Self>) {
        // 1. Let shouldPull be ! ReadableStreamDefaultControllerShouldCallPull(
        //    controller).
        // 2. If shouldPull is false, return.
        if !Self::ShouldCallPull(controller) {
            return;
        }

        // 3. If controller.[[pulling]] is true,
        if controller.is_pulling.get() {
            // a. Set controller.[[pullAgain]] to true.
            controller.will_pull_again.set(true);
            // b. Return.
            return;
        }

        // 4. Assert: controller.[[pullAgain]] is false.
        debug_assert!(!controller.will_pull_again.get());

        // 5. Set controller.[[pulling]] to true.
        controller.is_pulling.set(true);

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

    /// ReadableStreamDefaultControllerShouldCallPull
    /// (readable_stream_default_controller.cc:440-474).
    fn ShouldCallPull(controller: &Self) -> bool {
        // 1. Let stream be controller.[[controlledReadableStream]].
        let Some(stream) = controller.Stream() else {
            return false;
        };

        // 2. If ! ReadableStreamDefaultControllerCanCloseOrEnqueue(controller)
        //    is false, return false.
        if !Self::CanCloseOrEnqueue(controller) {
            return false;
        }

        // 3. If controller.[[started]] is false, return false.
        if !controller.is_started.get() {
            return false;
        }

        // 4. If ! IsReadableStreamLocked(stream) is true and !
        //    ReadableStreamGetNumReadRequests(stream) > 0, return true.
        if stream.IsLocked() && readable_stream::GetNumReadRequests(&stream) > 0 {
            return true;
        }

        // 5. Let desiredSize be ! ReadableStreamDefaultControllerGetDesiredSize.
        // 6. Assert: desiredSize is not null.
        // 7. If desiredSize > 0, return true.
        // 8. Return false.
        controller.GetDesiredSize().is_some_and(|desired_size| desired_size > 0.0)
    }

    /// ReadableStreamDefaultControllerClearAlgorithms
    /// (readable_stream_default_controller.cc:476-487).
    fn ClearAlgorithms(controller: &Self) {
        // 1. Set controller.[[pullAlgorithm]] to undefined.
        *controller.pull_algorithm.borrow_mut() = None;
        // 2. Set controller.[[cancelAlgorithm]] to undefined.
        *controller.cancel_algorithm.borrow_mut() = None;
        // 3. Set controller.[[strategySizeAlgorithm]] to undefined.
        *controller.strategy_size_algorithm.borrow_mut() = None;
    }

    /// SetUpReadableStreamDefaultController
    /// (readable_stream_default_controller.cc:489-593). `Err` is the
    /// exception the start algorithm threw.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn SetUp(
        i: &dyn ScriptInvocation,
        stream: &Rc<ReadableStream>,
        controller: &Rc<Self>,
        start_algorithm: StreamStartAlgorithm,
        pull_algorithm: StreamAlgorithm,
        cancel_algorithm: StreamAlgorithm,
        high_water_mark: f64,
        size_algorithm: StrategySizeAlgorithm,
    ) -> Result<(), Value> {
        // 1. Assert: stream.[[readableStreamController]] is undefined.
        debug_assert!(stream.readable_stream_controller.borrow().is_none());

        // 2. Set controller.[[controlledReadableStream]] to stream.
        *controller.controlled_readable_stream.borrow_mut() = Rc::downgrade(stream);

        // 3. Set controller.[[queue]] and controller.[[queueTotalSize]] to
        //    undefined, then perform ! ResetQueue(controller) (done by the
        //    constructor).

        // 5. Set controller.[[strategySizeAlgorithm]] to sizeAlgorithm and
        //    controller.[[strategyHWM]] to highWaterMark.
        *controller.strategy_size_algorithm.borrow_mut() = Some(size_algorithm);
        controller.strategy_high_water_mark.set(high_water_mark);

        // 6. Set controller.[[pullAlgorithm]] to pullAlgorithm.
        *controller.pull_algorithm.borrow_mut() = Some(pull_algorithm);

        // 7. Set controller.[[cancelAlgorithm]] to cancelAlgorithm.
        *controller.cancel_algorithm.borrow_mut() = Some(cancel_algorithm);

        // 8. Set stream.[[readableStreamController]] to controller.
        *stream.readable_stream_controller.borrow_mut() =
            Some(readable_stream::ReadableStreamController::Default(controller.clone()));

        // 9. Let startResult be the result of performing startAlgorithm. (This
        //    may throw an exception.)
        // 10. Let startPromise be a promise resolved with startResult.
        let start_promise = start_algorithm.Run(i)?;

        // 11-12. Upon fulfillment / rejection of startPromise.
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

    /// SetUpReadableStreamDefaultControllerFromUnderlyingSource
    /// (readable_stream_default_controller.cc:595-643).
    pub(super) fn SetUpFromUnderlyingSource(
        i: &dyn ScriptInvocation,
        stream: &Rc<ReadableStream>,
        underlying_source: &Value,
        high_water_mark: f64,
        size_algorithm: StrategySizeAlgorithm,
    ) -> Result<(), Value> {
        // 2. Let controller be ObjectCreate(the original value of
        //    ReadableStreamDefaultController's prototype property).
        let controller = Self::new();
        // Its wrapper is the value the underlying source's methods receive.
        let controller_value = i.NativeObjectValue(controller.clone());

        // 3. Let startAlgorithm be the following steps:
        //   a. Return ? InvokeOrNoop(underlyingSource, "start", « controller »).
        let start_algorithm = StreamStartAlgorithm::JavaScript {
            recv: underlying_source.clone(),
            method_name_for_error: "underlyingSource.start",
            controller: controller_value.clone(),
        };

        // 4. Let pullAlgorithm be ? CreateAlgorithmFromUnderlyingMethod
        //    (underlyingSource, "pull", 0, « controller »).
        let pull_algorithm = CreateAlgorithmFromUnderlyingMethod(
            i,
            underlying_source,
            "pull",
            "underlyingSource.pull",
            controller_value.clone(),
        )?;

        // 5. Let cancelAlgorithm be ? CreateAlgorithmFromUnderlyingMethod
        //    (underlyingSource, "cancel", 1, « »). Blink passes the
        //    controller as the extra argument here too.
        let cancel_algorithm = CreateAlgorithmFromUnderlyingMethod(
            i,
            underlying_source,
            "cancel",
            "underlyingSource.cancel",
            controller_value,
        )?;

        // 6. Perform ? SetUpReadableStreamDefaultController(stream,
        //    controller, startAlgorithm, pullAlgorithm, cancelAlgorithm,
        //    highWaterMark, sizeAlgorithm).
        Self::SetUp(
            i,
            stream,
            &controller,
            start_algorithm,
            pull_algorithm,
            cancel_algorithm,
            high_water_mark,
            size_algorithm,
        )
    }
}
