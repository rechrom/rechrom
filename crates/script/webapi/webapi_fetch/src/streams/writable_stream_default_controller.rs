//! WritableStreamDefaultController (Blink core/streams/
//! writable_stream_default_controller.cc / .h at 6c1d401f): the queue with
//! sizes (whose `"close"` marker is the `close_queued` flag, as in Blink),
//! the write / close processing, backpressure and the controller's
//! AbortController.

use super::miscellaneous_operations::{
    CreateAlgorithmFromUnderlyingMethod, CreateAlgorithmFromUnderlyingMethodWithoutExtraArg,
    StrategySizeAlgorithm, StreamAlgorithm, StreamStartAlgorithm, ToResolvedUndefinedPromise,
};
use super::stream_promise::Then;
use super::writable_stream::{self, Units, WritableState, WritableStream};
use interaction::abort::{AbortController, AbortSignal};
use interaction::script::{ScriptInvocation, ScriptNativeObject, ScriptPromise, Value};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::{Rc, Weak},
};

/// QueueWithSizes (queue_with_sizes.cc) of the write records.
#[derive(Default)]
struct QueueWithSizes {
    queue: VecDeque<(Value, f64)>,
    queue_total_size: f64,
}

impl QueueWithSizes {
    /// QueueWithSizes::DequeueValue (queue_with_sizes.cc:44-67).
    fn DequeueValue(&mut self) -> Option<Value> {
        let (value, size) = self.queue.pop_front()?;
        self.queue_total_size -= size;
        if self.queue_total_size < 0.0 {
            self.queue_total_size = 0.0;
        }
        Some(value)
    }
    /// QueueWithSizes::EnqueueValueWithSize (queue_with_sizes.cc:69-89).
    fn EnqueueValueWithSize(&mut self, value: Value, size: f64) -> bool {
        if !(size.is_finite() && size >= 0.0) {
            return false;
        }
        self.queue.push_back((value, size));
        self.queue_total_size += size;
        true
    }
    /// QueueWithSizes::PeekQueueValue (queue_with_sizes.cc:91-101).
    fn PeekQueueValue(&self) -> Option<Value> {
        self.queue.front().map(|(value, _)| value.clone())
    }
    /// QueueWithSizes::ResetQueue (queue_with_sizes.cc:103-110).
    fn ResetQueue(&mut self) {
        self.queue.clear();
        self.queue_total_size = 0.0;
    }
}

/// WritableStreamDefaultController (writable_stream_default_controller.h).
/// Its stream is a weak back pointer: the stream owns the controller.
pub struct WritableStreamDefaultController {
    controlled_writable_stream: RefCell<Weak<WritableStream>>,
    queue: RefCell<QueueWithSizes>,
    close_queued: Cell<bool>,
    started: Cell<bool>,
    strategy_high_water_mark: Cell<f64>,
    strategy_size_algorithm: RefCell<Option<StrategySizeAlgorithm>>,
    write_algorithm: RefCell<Option<StreamAlgorithm>>,
    close_algorithm: RefCell<Option<StreamAlgorithm>>,
    abort_algorithm: RefCell<Option<StreamAlgorithm>>,
    abort_controller: RefCell<Option<Rc<AbortController>>>,
}

impl ScriptNativeObject for WritableStreamDefaultController {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "WritableStreamDefaultController"
    }
    // WritableStreamDefaultController::Trace
    // (writable_stream_default_controller.cc:489-500): the long-lived
    // algorithms before the queue (see ReadableStreamDefaultController).
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        for algorithm in [&self.write_algorithm, &self.close_algorithm, &self.abort_algorithm] {
            if let Some(algorithm) = &*algorithm.borrow() {
                algorithm.VisitScriptValues(visit);
            }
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
        if let Some(controller) = self.abort_controller.borrow().clone() {
            visit(controller);
        }
        for algorithm in [&self.write_algorithm, &self.close_algorithm, &self.abort_algorithm] {
            if let Some(algorithm) = &*algorithm.borrow() {
                algorithm.VisitNativeObjects(visit);
            }
        }
    }
}

impl WritableStreamDefaultController {
    /// WritableStreamDefaultController::WritableStreamDefaultController
    /// (writable_stream_default_controller.cc:122-123).
    pub(super) fn new() -> Rc<Self> {
        Rc::new(Self {
            controlled_writable_stream: RefCell::new(Weak::new()),
            queue: RefCell::new(QueueWithSizes::default()),
            close_queued: Cell::new(false),
            started: Cell::new(false),
            strategy_high_water_mark: Cell::new(0.0),
            strategy_size_algorithm: RefCell::new(None),
            write_algorithm: RefCell::new(None),
            close_algorithm: RefCell::new(None),
            abort_algorithm: RefCell::new(None),
            abort_controller: RefCell::new(None),
        })
    }

    pub(super) fn Stream(&self) -> Option<Rc<WritableStream>> {
        self.controlled_writable_stream.borrow().upgrade()
    }
    pub(super) fn Started(&self) -> bool {
        self.started.get()
    }

    /// The `signal` attribute (writable_stream_default_controller.cc:
    /// 695-697).
    pub fn signal(&self) -> Option<Rc<AbortSignal>> {
        self.abort_controller
            .borrow()
            .as_ref()
            .map(|controller| controller.Signal().clone())
    }

    /// WritableStreamDefaultController::Abort (writable_stream_default_
    /// controller.cc:699-702): signal abort on [[abortController]].
    pub(super) fn Abort(&self, i: &dyn ScriptInvocation, reason: Value) {
        let controller = self.abort_controller.borrow().clone();
        if let Some(controller) = controller {
            controller.Abort(i, reason);
        }
    }

    /// The `error(e)` method (writable_stream_default_controller.cc:130-144).
    pub fn error(i: &dyn ScriptInvocation, controller: &Rc<Self>, e: Value) {
        // 1. Let state be this.[[controlledWritableStream]].[[state]].
        // 2. If state is not "writable", return.
        if !controller.Stream().is_some_and(|stream| stream.IsWritable()) {
            return;
        }
        // 3. Perform ! WritableStreamDefaultControllerError(this, e).
        Self::Error(i, controller, e);
    }

    /// [[AbortSteps]] (writable_stream_default_controller.cc:146-160).
    pub(super) fn AbortSteps(&self, i: &dyn ScriptInvocation, reason: Value) -> Option<ScriptPromise> {
        // 1. Let result be the result of performing this.[[abortAlgorithm]],
        //    passing reason.
        let algorithm = self.abort_algorithm.borrow().clone();
        let result = match algorithm {
            Some(algorithm) => algorithm.Run(i, &[reason]),
            None => ToResolvedUndefinedPromise(i),
        };
        // 2. Perform ! WritableStreamDefaultControllerClearAlgorithms(this).
        Self::ClearAlgorithms(self);
        // 3. Return result.
        result
    }

    /// [[ErrorSteps]] (writable_stream_default_controller.cc:162-166).
    pub(super) fn ErrorSteps(&self) {
        // 1. Perform ! ResetQueue(this).
        self.queue.borrow_mut().ResetQueue();
    }

    /// SetUpWritableStreamDefaultController
    /// (writable_stream_default_controller.cc:171-306). `Err` is the
    /// exception the start algorithm threw.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn SetUp(
        i: &dyn ScriptInvocation,
        stream: &Rc<WritableStream>,
        controller: &Rc<Self>,
        start_algorithm: StreamStartAlgorithm,
        write_algorithm: StreamAlgorithm,
        close_algorithm: StreamAlgorithm,
        abort_algorithm: StreamAlgorithm,
        high_water_mark: f64,
        size_algorithm: StrategySizeAlgorithm,
        abort: Rc<AbortController>,
    ) -> Result<(), Value> {
        // 2. Set controller.[[controlledWritableStream]] to stream.
        *controller.controlled_writable_stream.borrow_mut() = Rc::downgrade(stream);
        // 3. Set stream.[[writableStreamController]] to controller.
        stream.SetController(Some(controller.clone()));
        // 5. Set controller.[[abortController]] to a new AbortController.
        *controller.abort_controller.borrow_mut() = Some(abort);
        // 6. Set controller.[[started]] to false.
        controller.started.set(false);
        // 7-8. The strategy.
        *controller.strategy_size_algorithm.borrow_mut() = Some(size_algorithm);
        controller.strategy_high_water_mark.set(high_water_mark);
        // 9-11. The algorithms.
        *controller.write_algorithm.borrow_mut() = Some(write_algorithm);
        *controller.close_algorithm.borrow_mut() = Some(close_algorithm);
        *controller.abort_algorithm.borrow_mut() = Some(abort_algorithm);
        // 12. Let backpressure be ! WritableStreamDefaultControllerGetBackpressure(
        //     controller).
        let backpressure = Self::GetBackpressure(controller);
        // 13. Perform ! WritableStreamUpdateBackpressure(stream, backpressure).
        writable_stream::UpdateBackpressure(i, stream, backpressure);
        // 14. Let startResult be the result of performing startAlgorithm.
        // 15. Let startPromise be a promise resolved with startResult.
        let start_promise = start_algorithm.Run(i)?;
        // 16-17. Upon fulfillment / rejection of startPromise.
        let (fulfilled_stream, rejected_stream) = (stream.clone(), stream.clone());
        Then(
            i,
            &start_promise,
            vec![stream.clone() as Rc<dyn ScriptNativeObject>],
            move |i, _| {
                // a. Assert: stream.[[state]] is "writable" or "erroring".
                // b. Set controller.[[started]] to true.
                let Some(controller) = fulfilled_stream.Controller() else {
                    return;
                };
                controller.started.set(true);
                // c. Perform ! WritableStreamDefaultControllerAdvanceQueueIfNeeded.
                Self::AdvanceQueueIfNeeded(i, &controller);
                i.TraceNativeObject(fulfilled_stream.clone());
            },
            move |i, r| {
                // b. Set controller.[[started]] to true.
                if let Some(controller) = rejected_stream.Controller() {
                    controller.started.set(true);
                }
                // c. Perform ! WritableStreamDealWithRejection(stream, r).
                writable_stream::DealWithRejection(i, &rejected_stream, r);
                i.TraceNativeObject(rejected_stream.clone());
            },
        );
        Ok(())
    }

    /// SetUpWritableStreamDefaultControllerFromUnderlyingSink
    /// (writable_stream_default_controller.cc:308-370).
    pub(super) fn SetUpFromUnderlyingSink(
        i: &dyn ScriptInvocation,
        stream: &Rc<WritableStream>,
        underlying_sink: &Value,
        high_water_mark: f64,
        size_algorithm: StrategySizeAlgorithm,
        abort: Rc<AbortController>,
    ) -> Result<(), Value> {
        // 1. Let controller be ObjectCreate(the original value of
        //    WritableStreamDefaultController's prototype property).
        let controller = Self::new();
        let controller_value = i.NativeObjectValue(controller.clone());
        // 2. Let startAlgorithm be the following steps:
        //    a. Return ? InvokeOrNoop(underlyingSink, "start", « controller »).
        let start_algorithm = StreamStartAlgorithm::JavaScript {
            recv: underlying_sink.clone(),
            method_name_for_error: "underlyingSink.start",
            controller: controller_value.clone(),
        };
        // 3. Let writeAlgorithm be ? CreateAlgorithmFromUnderlyingMethod(
        //    underlyingSink, "write", 1, « controller »).
        let write_algorithm = CreateAlgorithmFromUnderlyingMethod(
            i,
            underlying_sink,
            "write",
            "underlyingSink.write",
            controller_value,
        )?;
        // 4. Let closeAlgorithm be ? CreateAlgorithmFromUnderlyingMethod(
        //    underlyingSink, "close", 0, « »).
        let close_algorithm = CreateAlgorithmFromUnderlyingMethodWithoutExtraArg(
            i,
            underlying_sink,
            "close",
            "underlyingSink.close",
        )?;
        // 5. Let abortAlgorithm be ? CreateAlgorithmFromUnderlyingMethod(
        //    underlyingSink, "abort", 1, « »).
        let abort_algorithm = CreateAlgorithmFromUnderlyingMethodWithoutExtraArg(
            i,
            underlying_sink,
            "abort",
            "underlyingSink.abort",
        )?;
        // 6. Perform ? SetUpWritableStreamDefaultController(...).
        Self::SetUp(
            i,
            stream,
            &controller,
            start_algorithm,
            write_algorithm,
            close_algorithm,
            abort_algorithm,
            high_water_mark,
            size_algorithm,
            abort,
        )
    }

    /// WritableStreamDefaultControllerClose
    /// (writable_stream_default_controller.cc:372-384).
    pub(super) fn Close(i: &dyn ScriptInvocation, controller: &Rc<Self>) {
        // 1. Perform ! EnqueueValueWithSize(controller, "close", 0).
        controller.close_queued.set(true);
        // 2. Perform ! WritableStreamDefaultControllerAdvanceQueueIfNeeded.
        Self::AdvanceQueueIfNeeded(i, controller);
    }

    /// WritableStreamDefaultControllerGetChunkSize
    /// (writable_stream_default_controller.cc:386-417).
    pub(super) fn GetChunkSize(i: &dyn ScriptInvocation, controller: &Rc<Self>, chunk: &Value) -> f64 {
        let algorithm = controller.strategy_size_algorithm.borrow().clone();
        let Some(algorithm) = algorithm else {
            // The stream is already stopped or stopping.
            return 1.0;
        };
        // 1. Let returnValue be the result of performing
        //    controller.[[strategySizeAlgorithm]], passing in chunk.
        match algorithm.Run(i, chunk) {
            Ok(size) => size,
            // 2. If returnValue is an abrupt completion,
            Err(e) => {
                // a. Perform ! WritableStreamDefaultControllerErrorIfNeeded(
                //    controller, returnValue.[[Value]]).
                Self::ErrorIfNeeded(i, controller, e);
                // b. Return 1.
                1.0
            }
        }
    }

    /// WritableStreamDefaultControllerGetDesiredSize
    /// (writable_stream_default_controller.cc:419-425).
    pub fn GetDesiredSize(&self) -> f64 {
        self.strategy_high_water_mark.get() - self.queue.borrow().queue_total_size
    }

    /// WritableStreamDefaultControllerWrite
    /// (writable_stream_default_controller.cc:427-474).
    pub(super) fn Write(i: &dyn ScriptInvocation, controller: &Rc<Self>, chunk: Value, chunk_size: f64) {
        // 2. Let enqueueResult be EnqueueValueWithSize(controller,
        //    writeRecord, chunkSize).
        let enqueued = controller.queue.borrow_mut().EnqueueValueWithSize(chunk, chunk_size);
        // 3. If enqueueResult is an abrupt completion,
        if !enqueued {
            let e = i.RangeError(&Units(
                "The return value of a queuing strategy's size function must be a finite, non-NaN, non-negative number",
            ));
            // a. Perform ! WritableStreamDefaultControllerErrorIfNeeded(
            //    controller, enqueueResult.[[Value]]).
            Self::ErrorIfNeeded(i, controller, e);
            // b. Return.
            return;
        }
        // 4. Let stream be controller.[[controlledWritableStream]].
        let Some(stream) = controller.Stream() else {
            return;
        };
        // 5. If ! WritableStreamCloseQueuedOrInFlight(stream) is false and
        //    stream.[[state]] is "writable",
        if !writable_stream::CloseQueuedOrInFlight(&stream) && stream.IsWritable() {
            // a. Let backpressure be ! GetBackpressure(controller).
            let backpressure = Self::GetBackpressure(controller);
            // b. Perform ! WritableStreamUpdateBackpressure(stream,
            //    backpressure).
            writable_stream::UpdateBackpressure(i, &stream, backpressure);
        }
        // 6. Perform ! WritableStreamDefaultControllerAdvanceQueueIfNeeded.
        Self::AdvanceQueueIfNeeded(i, controller);
    }

    /// WritableStreamDefaultControllerErrorIfNeeded
    /// (writable_stream_default_controller.cc:476-487).
    pub(super) fn ErrorIfNeeded(i: &dyn ScriptInvocation, controller: &Rc<Self>, error: Value) {
        // 1. If controller.[[controlledWritableStream]].[[state]] is
        //    "writable", perform ! WritableStreamDefaultControllerError(
        //    controller, error).
        if controller.Stream().is_some_and(|stream| stream.IsWritable()) {
            Self::Error(i, controller, error);
        }
    }

    /// WritableStreamDefaultControllerClearAlgorithms
    /// (writable_stream_default_controller.cc:502-516).
    fn ClearAlgorithms(controller: &Self) {
        *controller.write_algorithm.borrow_mut() = None;
        *controller.close_algorithm.borrow_mut() = None;
        *controller.abort_algorithm.borrow_mut() = None;
        *controller.strategy_size_algorithm.borrow_mut() = None;
    }

    /// WritableStreamDefaultControllerAdvanceQueueIfNeeded
    /// (writable_stream_default_controller.cc:518-572).
    fn AdvanceQueueIfNeeded(i: &dyn ScriptInvocation, controller: &Rc<Self>) {
        // 1. Let stream be controller.[[controlledWritableStream]].
        let Some(stream) = controller.Stream() else {
            return;
        };
        // 2. If controller.[[started]] is false, return.
        if !controller.started.get() {
            return;
        }
        // 3. If stream.[[inFlightWriteRequest]] is not undefined, return.
        if stream.HasInFlightWriteRequest() {
            return;
        }
        // 4. Let state be stream.[[state]].
        match stream.GetState() {
            // 5. If state is "closed" or "errored", return.
            WritableState::Closed | WritableState::Errored => return,
            // 6. If state is "erroring",
            WritableState::Erroring => {
                // a. Perform ! WritableStreamFinishErroring(stream).
                writable_stream::FinishErroring(i, &stream);
                // b. Return.
                return;
            }
            WritableState::Writable => {}
        }
        // 7. If controller.[[queue]] is empty, return.
        let chunk = controller.queue.borrow().PeekQueueValue();
        let Some(chunk) = chunk else {
            // Empty queue + close_queued implies the "close" marker.
            if controller.close_queued.get() {
                Self::ProcessClose(i, controller);
            }
            return;
        };
        // 8-10. Otherwise, perform !
        //       WritableStreamDefaultControllerProcessWrite(controller, chunk).
        Self::ProcessWrite(i, controller, chunk);
    }

    /// WritableStreamDefaultControllerProcessClose
    /// (writable_stream_default_controller.cc:574-644).
    fn ProcessClose(i: &dyn ScriptInvocation, controller: &Rc<Self>) {
        // 1. Let stream be controller.[[controlledWritableStream]].
        let Some(stream) = controller.Stream() else {
            return;
        };
        // 2. Perform ! WritableStreamMarkCloseRequestInFlight(stream).
        writable_stream::MarkCloseRequestInFlight(&stream);
        // 3. Perform ! DequeueValue(controller) (the "close" marker).
        controller.close_queued.set(false);
        // 5. Let sinkClosePromise be the result of performing
        //    controller.[[closeAlgorithm]].
        let algorithm = controller.close_algorithm.borrow().clone();
        let sink_close_promise = match algorithm {
            Some(algorithm) => algorithm.Run(i, &[]),
            None => ToResolvedUndefinedPromise(i),
        };
        // 6. Perform ! WritableStreamDefaultControllerClearAlgorithms.
        Self::ClearAlgorithms(controller);
        let Some(sink_close_promise) = sink_close_promise else {
            return;
        };
        // 7-8. Upon fulfillment / rejection of sinkClosePromise.
        let (fulfilled_stream, rejected_stream) = (stream.clone(), stream.clone());
        Then(
            i,
            &sink_close_promise,
            vec![stream.clone() as Rc<dyn ScriptNativeObject>],
            move |i, _| {
                // a. Perform ! WritableStreamFinishInFlightClose(stream).
                writable_stream::FinishInFlightClose(i, &fulfilled_stream);
                i.TraceNativeObject(fulfilled_stream.clone());
            },
            move |i, reason| {
                // a. Perform ! WritableStreamFinishInFlightCloseWithError(
                //    stream, reason).
                writable_stream::FinishInFlightCloseWithError(i, &rejected_stream, reason);
                i.TraceNativeObject(rejected_stream.clone());
            },
        );
    }

    /// WritableStreamDefaultControllerProcessWrite
    /// (writable_stream_default_controller.cc:646-664, with
    /// ProcessWriteResolveFunction / ProcessWriteRejectFunction at 24-109).
    fn ProcessWrite(i: &dyn ScriptInvocation, controller: &Rc<Self>, chunk: Value) {
        // 1. Let stream be controller.[[controlledWritableStream]].
        let Some(stream) = controller.Stream() else {
            return;
        };
        // 2. Perform ! WritableStreamMarkFirstWriteRequestInFlight(stream).
        writable_stream::MarkFirstWriteRequestInFlight(&stream);
        // 3. Let sinkWritePromise be the result of performing
        //    controller.[[writeAlgorithm]], passing in chunk.
        let algorithm = controller.write_algorithm.borrow().clone();
        let sink_write_promise = match algorithm {
            Some(algorithm) => algorithm.Run(i, &[chunk]),
            None => ToResolvedUndefinedPromise(i),
        };
        let Some(sink_write_promise) = sink_write_promise else {
            return;
        };
        let (fulfilled_stream, rejected_stream) = (stream.clone(), stream.clone());
        let (fulfilled_controller, rejected_controller) = (controller.clone(), controller.clone());
        Then(
            i,
            &sink_write_promise,
            vec![stream.clone() as Rc<dyn ScriptNativeObject>],
            move |i, _| {
                let (stream, controller) = (&fulfilled_stream, &fulfilled_controller);
                // 4.a. Perform ! WritableStreamFinishInFlightWrite(stream).
                writable_stream::FinishInFlightWrite(i, stream);
                // b. Let state be stream.[[state]].
                let state = stream.GetState();
                // d. Perform ! DequeueValue(controller).
                controller.queue.borrow_mut().DequeueValue();
                // e. If ! WritableStreamCloseQueuedOrInFlight(stream) is false
                //    and state is "writable",
                if !writable_stream::CloseQueuedOrInFlight(stream) && state == WritableState::Writable {
                    // i. Let backpressure be ! GetBackpressure(controller).
                    let backpressure = Self::GetBackpressure(controller);
                    // ii. Perform ! WritableStreamUpdateBackpressure(stream,
                    //     backpressure).
                    writable_stream::UpdateBackpressure(i, stream, backpressure);
                }
                // f. Perform ! WritableStreamDefaultControllerAdvanceQueueIfNeeded.
                Self::AdvanceQueueIfNeeded(i, controller);
                i.TraceNativeObject(stream.clone());
            },
            move |i, reason| {
                // 5.a. If stream.[[state]] is "writable", perform !
                //      WritableStreamDefaultControllerClearAlgorithms.
                if rejected_stream.IsWritable() {
                    Self::ClearAlgorithms(&rejected_controller);
                }
                // b. Perform ! WritableStreamFinishInFlightWriteWithError(stream,
                //    reason).
                writable_stream::FinishInFlightWriteWithError(i, &rejected_stream, reason);
                i.TraceNativeObject(rejected_stream.clone());
            },
        );
    }

    /// WritableStreamDefaultControllerGetBackpressure
    /// (writable_stream_default_controller.cc:666-675).
    pub(super) fn GetBackpressure(controller: &Self) -> bool {
        // 1. Let desiredSize be ! GetDesiredSize(controller).
        // 2. Return desiredSize ≤ 0.
        controller.GetDesiredSize() <= 0.0
    }

    /// WritableStreamDefaultControllerError
    /// (writable_stream_default_controller.cc:677-693).
    pub(super) fn Error(i: &dyn ScriptInvocation, controller: &Rc<Self>, error: Value) {
        // 1. Let stream be controller.[[controlledWritableStream]].
        let Some(stream) = controller.Stream() else {
            return;
        };
        // 3. Perform ! WritableStreamDefaultControllerClearAlgorithms.
        Self::ClearAlgorithms(controller);
        // 4. Perform ! WritableStreamStartErroring(stream, error).
        writable_stream::StartErroring(i, &stream, error);
    }
}
