//! TransformStream and TransformStreamDefaultController (Blink core/streams/
//! transform_stream.cc, transform_stream_default_controller.cc and
//! transform_stream_transformer.h at 6c1d401f).
//!
//! A TransformStream owns its readable and writable sides; their
//! algorithms are the native default sink / source algorithms below, which
//! hold the TransformStream as a Member. A TransformStream created from C++
//! (TextEncoderStream, TextDecoderStream, CompressionStream,
//! DecompressionStream) runs a [`TransformStreamTransformer`].

use super::miscellaneous_operations::{
    CallOrNoop1, CreateAlgorithmFromResolvedMethod, CreateAlgorithmFromUnderlyingMethod,
    NativeStreamAlgorithm, RejectedPromise, ResolveMethod, ScriptValueToObject,
    StrategySizeAlgorithm, StrategyUnpacker, StreamAlgorithm, StreamStartAlgorithm,
    ToResolvedUndefinedPromise,
};
use super::readable_stream::{self, ReadableStream, State};
use super::readable_stream_default_controller::ReadableStreamDefaultController;
use super::stream_promise::{PassReason, StreamPromiseResolver, ThenDerived};
use super::writable_stream::{self, Units, WritableStream};
use super::writable_stream_default_controller::WritableStreamDefaultController;
use interaction::abort::AbortController;
use interaction::script::{ScriptInvocation, ScriptNativeObject, ScriptPromise, Value};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

/// TransformStreamTransformer (transform_stream_transformer.h): the native
/// transform and flush of a TransformStream created from C++. `Err` is the
/// exception the step threw (Blink's ExceptionState), which rejects the
/// step's promise.
// Kept: TransformStreamTransformer, a Blink virtual class (TextEncoderStream,
// TextDecoderTransformer, DeflateTransformer, InflateTransformer).
pub trait TransformStreamTransformer {
    fn Transform(
        &self,
        i: &dyn ScriptInvocation,
        chunk: Value,
        controller: &Rc<TransformStreamDefaultController>,
    ) -> Result<(), Value>;
    fn Flush(&self, i: &dyn ScriptInvocation, controller: &Rc<TransformStreamDefaultController>) -> Result<(), Value>;
}

/// TransformStream (transform_stream.h).
pub struct TransformStream {
    had_backpressure: Cell<bool>,
    backpressure_change_promise: RefCell<Option<Rc<StreamPromiseResolver>>>,
    readable: RefCell<Option<Rc<ReadableStream>>>,
    writable: RefCell<Option<Rc<WritableStream>>>,
    transform_stream_controller: RefCell<Option<Rc<TransformStreamDefaultController>>>,
}

impl ScriptNativeObject for TransformStream {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "TransformStream"
    }
    // TransformStream::Trace (transform_stream.cc:276-284).
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        if let Some(resolver) = &*self.backpressure_change_promise.borrow() {
            resolver.VisitScriptValues(visit);
        }
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Some(readable) = self.readable.borrow().clone() {
            visit(readable);
        }
        if let Some(writable) = self.writable.borrow().clone() {
            visit(writable);
        }
        if let Some(controller) = self.transform_stream_controller.borrow().clone() {
            visit(controller);
        }
    }
}

impl TransformStream {
    fn new() -> Rc<Self> {
        Rc::new(Self {
            // [[backpressure]] starts true (set by Initialize).
            had_backpressure: Cell::new(true),
            backpressure_change_promise: RefCell::new(None),
            readable: RefCell::new(None),
            writable: RefCell::new(None),
            transform_stream_controller: RefCell::new(None),
        })
    }
    /// The `readable` attribute.
    pub fn Readable(&self) -> Option<Rc<ReadableStream>> {
        self.readable.borrow().clone()
    }
    /// The `writable` attribute.
    pub fn Writable(&self) -> Option<Rc<WritableStream>> {
        self.writable.borrow().clone()
    }
    fn Controller(&self) -> Option<Rc<TransformStreamDefaultController>> {
        self.transform_stream_controller.borrow().clone()
    }
    /// TransformStream::GetReadableController (transform_stream.cc:269-274).
    fn GetReadableController(&self) -> Option<Rc<ReadableStreamDefaultController>> {
        self.Readable()?.Controller()
    }
}

/// The algorithms Initialize gives the readable and writable sides
/// (transform_stream.cc:312-608), each holding its TransformStream.
enum DefaultAlgorithmKind {
    SinkWrite,
    SinkAbort,
    SinkClose,
    SourcePull,
    SourceCancel,
}

struct DefaultAlgorithm {
    // The stream owns both controllers' algorithms (transform_stream.cc:
    // 752-831). Trace the back edge through VisitNativeObjects, like the
    // controller's controlled_transform_stream, so the wrapper graph keeps
    // either endpoint usable without an Rc cycle after realm teardown.
    stream: Weak<TransformStream>,
    kind: DefaultAlgorithmKind,
}

impl NativeStreamAlgorithm for DefaultAlgorithm {
    fn Run(&self, i: &dyn ScriptInvocation, argv: &[Value]) -> Option<ScriptPromise> {
        let stream = &self.stream.upgrade()?;
        let argument = argv.first().cloned().unwrap_or_else(|| i.Undefined());
        match self.kind {
            // DefaultSinkWriteAlgorithm (transform_stream.cc:312-407).
            DefaultAlgorithmKind::SinkWrite => {
                let chunk = argument;
                // 2. Let controller be stream.[[transformStreamController]].
                let controller = stream.Controller()?;
                // 3. If stream.[[backpressure]] is true,
                if stream.had_backpressure.get() {
                    // a. Let backpressureChangePromise be
                    //    stream.[[backpressureChangePromise]].
                    let backpressure_change_promise = stream.backpressure_change_promise.borrow().clone()?;
                    // c. Return the result of reacting to
                    //    backpressureChangePromise with a fulfillment handler.
                    let reacting = stream.clone();
                    return ThenDerived(
                        i,
                        &backpressure_change_promise.Promise(),
                        vec![stream.clone() as Rc<dyn ScriptNativeObject>],
                        move |i, _| {
                            // i. Let writable be stream.[[writable]].
                            let Some(writable) = reacting.Writable() else {
                                return Ok(i.Undefined());
                            };
                            // ii. Let state be writable.[[state]].
                            // iii. If state is "erroring", throw
                            //      writable.[[storedError]].
                            if writable.IsErroring() {
                                return Err(writable.GetStoredError(i));
                            }
                            // v. Return ! TransformStreamDefaultControllerPerformTransform(
                            //    controller, chunk).
                            let Some(controller) = reacting.Controller() else {
                                return Ok(i.Undefined());
                            };
                            match TransformStreamDefaultController::PerformTransform(i, &controller, chunk.clone()) {
                                Some(promise) => Ok(promise.0),
                                None => Ok(i.Undefined()),
                            }
                        },
                        PassReason,
                    );
                }
                // 4. Return ! TransformStreamDefaultControllerPerformTransform(
                //    controller, chunk).
                TransformStreamDefaultController::PerformTransform(i, &controller, chunk)
            }
            // DefaultSinkAbortAlgorithm (transform_stream.cc:409-436).
            DefaultAlgorithmKind::SinkAbort => {
                // 1. Perform ! TransformStreamError(stream, reason).
                Error(i, stream, argument);
                // 2. Return a promise resolved with undefined.
                ToResolvedUndefinedPromise(i)
            }
            // DefaultSinkCloseAlgorithm (transform_stream.cc:438-540).
            DefaultAlgorithmKind::SinkClose => {
                // 1. Let readable be stream.[[readable]].
                // 2. Let controller be stream.[[transformStreamController]].
                let controller = stream.Controller()?;
                // 3. Let flushPromise be the result of performing
                //    controller.[[flushAlgorithm]].
                let algorithm = controller.flush_algorithm.borrow().clone();
                let flush_promise = match algorithm {
                    Some(algorithm) => algorithm.Run(i, &[]),
                    None => ToResolvedUndefinedPromise(i),
                }?;
                // 4. Perform ! TransformStreamDefaultControllerClearAlgorithms.
                TransformStreamDefaultController::ClearAlgorithms(&controller);
                // 5. Return the result of reacting to flushPromise:
                let (fulfilled, rejected) = (stream.clone(), stream.clone());
                ThenDerived(
                    i,
                    &flush_promise,
                    vec![stream.clone() as Rc<dyn ScriptNativeObject>],
                    move |i, _| {
                        let Some(readable) = fulfilled.Readable() else {
                            return Ok(i.Undefined());
                        };
                        // a. If readable.[[state]] is "errored", throw
                        //    readable.[[storedError]].
                        if readable.state.get() == State::Errored {
                            return Err(readable.GetStoredError(i));
                        }
                        // b. Let readableController be
                        //    readable.[[readableStreamController]].
                        // c. If ! CanCloseOrEnqueue(readableController) is
                        //    true, perform ! Close(readableController).
                        if let Some(readable_controller) = fulfilled.GetReadableController() {
                            if ReadableStreamDefaultController::CanCloseOrEnqueue(&readable_controller) {
                                ReadableStreamDefaultController::Close(i, &readable_controller);
                            }
                        }
                        i.TraceNativeObject(fulfilled.clone());
                        Ok(i.Undefined())
                    },
                    move |i, r| {
                        // a. Perform ! TransformStreamError(stream, r).
                        Error(i, &rejected, r);
                        i.TraceNativeObject(rejected.clone());
                        // b. Throw readable.[[storedError]].
                        Err(rejected
                            .Readable()
                            .map(|readable| readable.GetStoredError(i))
                            .unwrap_or_else(|| i.Undefined()))
                    },
                )
            }
            // DefaultSourcePullAlgorithm (transform_stream.cc:542-576).
            DefaultAlgorithmKind::SourcePull => {
                // 3. Perform ! TransformStreamSetBackpressure(stream, false).
                SetBackpressure(i, stream, false);
                // 4. Return stream.[[backpressureChangePromise]].
                stream
                    .backpressure_change_promise
                    .borrow()
                    .as_ref()
                    .map(|resolver| resolver.Promise())
            }
            // DefaultSourceCancelAlgorithm (transform_stream.cc:578-608).
            DefaultAlgorithmKind::SourceCancel => {
                // a. Perform ! TransformStreamErrorWritableAndUnblockWrite(
                //    stream, reason).
                ErrorWritableAndUnblockWrite(i, stream, argument);
                // b. Return a promise resolved with undefined.
                ToResolvedUndefinedPromise(i)
            }
        }
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Some(stream) = self.stream.upgrade() {
            visit(stream);
        }
    }
}

/// TransformStream::TransformAlgorithm / FlushAlgorithm
/// (transform_stream.cc:30-123): delegate to a TransformStreamTransformer.
struct TransformerAlgorithm {
    transformer: Rc<dyn TransformStreamTransformer>,
    controller: RefCell<Weak<TransformStreamDefaultController>>,
    flush: bool,
}

impl NativeStreamAlgorithm for TransformerAlgorithm {
    fn Run(&self, i: &dyn ScriptInvocation, argv: &[Value]) -> Option<ScriptPromise> {
        let controller = self.controller.borrow().upgrade()?;
        if !i.ContextIsValid() {
            return RejectedPromise(i, i.TypeError(&Units("invalid realm")));
        }
        let result = if self.flush {
            self.transformer.Flush(i, &controller)
        } else {
            let chunk = argv.first().cloned().unwrap_or_else(|| i.Undefined());
            self.transformer.Transform(i, chunk, &controller)
        };
        match result {
            Ok(()) => ToResolvedUndefinedPromise(i),
            Err(e) => RejectedPromise(i, e),
        }
    }
}

/// TransformStream::Create(script_state, transformer, writable_strategy,
/// readable_strategy) and InitInternal (transform_stream.cc:153-169,
/// 610-750): the `new TransformStream(...)` constructor. `abort` is the
/// writable side's AbortController.
pub fn Create(
    i: &dyn ScriptInvocation,
    raw_transformer: Value,
    raw_writable_strategy: Value,
    raw_readable_strategy: Value,
    abort: Rc<AbortController>,
) -> Result<Rc<TransformStream>, Value> {
    let stream = TransformStream::new();
    // Perform the "transformer = {}" step from the function signature.
    let transformer = ScriptValueToObject(i, raw_transformer)?;
    // Perform the "writableStrategy = {}" / "readableStrategy = {}" steps.
    let writable_strategy_unpacker = StrategyUnpacker::new(i, raw_writable_strategy)?;
    let readable_strategy_unpacker = StrategyUnpacker::new(i, raw_readable_strategy)?;

    // 4. Let writableType be ? GetV(transformer, "writableType").
    let writable_type = i.Get(&transformer, "writableType")?;
    // 5. If writableType is not undefined, throw a RangeError exception.
    if !i.IsUndefined(&writable_type) {
        return Err(i.RangeError(&Units("Invalid writableType was specified")));
    }
    // 6-8. The writable side's size algorithm and high water mark (1).
    let writable_size_algorithm = writable_strategy_unpacker.MakeSizeAlgorithm(i)?;
    let writable_high_water_mark = writable_strategy_unpacker.GetHighWaterMark(i, 1.0)?;

    // 9. Let readableType be ? GetV(transformer, "readableType").
    let readable_type = i.Get(&transformer, "readableType")?;
    // 10. If readableType is not undefined, throw a RangeError exception.
    if !i.IsUndefined(&readable_type) {
        return Err(i.RangeError(&Units("Invalid readableType was specified")));
    }
    // 11-13. The readable side's size algorithm and high water mark (0).
    let readable_size_algorithm = readable_strategy_unpacker.MakeSizeAlgorithm(i)?;
    let readable_high_water_mark = readable_strategy_unpacker.GetHighWaterMark(i, 0.0)?;

    // 14. Let startPromise be a new promise.
    let start_promise = StreamPromiseResolver::Create(i).ok_or_else(|| i.Undefined())?;

    // 15. Perform ! InitializeTransformStream(this, startPromise, ...).
    Initialize(
        i,
        &stream,
        &start_promise,
        writable_high_water_mark,
        writable_size_algorithm,
        readable_high_water_mark,
        readable_size_algorithm,
        abort,
    )?;

    // 16. Perform ? SetUpTransformStreamDefaultControllerFromTransformer(this,
    //     transformer).
    let controller_value = TransformStreamDefaultController::SetUpFromTransformer(i, &stream, &transformer)?;

    // 17. If transformerDict["start"] exists, resolve startPromise with the
    //     result of invoking it with « this.[[transformStreamController]] »;
    //     otherwise with undefined.
    let start_result = CallOrNoop1(i, &transformer, "start", "transformer.start", controller_value)?;
    start_promise.ResolveWith(i, start_result);
    Ok(stream)
}

/// TransformStream::Create(script_state, transformer) (transform_stream.cc:
/// 171-191): a stream over a TransformStreamTransformer, with a writable
/// high water mark of 1 and a readable one of 0.
pub fn CreateWithTransformer(
    i: &dyn ScriptInvocation,
    transformer: Rc<dyn TransformStreamTransformer>,
    abort: Rc<AbortController>,
) -> Result<Rc<TransformStream>, Value> {
    let transform_algorithm = Rc::new(TransformerAlgorithm {
        transformer: transformer.clone(),
        controller: RefCell::new(Weak::new()),
        flush: false,
    });
    let flush_algorithm = Rc::new(TransformerAlgorithm {
        transformer,
        controller: RefCell::new(Weak::new()),
        flush: true,
    });
    let stream = CreateWithAlgorithms(
        i,
        StreamStartAlgorithm::Trivial,
        StreamAlgorithm::Native(transform_algorithm.clone()),
        StreamAlgorithm::Native(flush_algorithm.clone()),
        1.0,
        StrategySizeAlgorithm::Default,
        0.0,
        StrategySizeAlgorithm::Default,
        abort,
    )?;
    if let Some(controller) = stream.Controller() {
        *transform_algorithm.controller.borrow_mut() = Rc::downgrade(&controller);
        *flush_algorithm.controller.borrow_mut() = Rc::downgrade(&controller);
    }
    Ok(stream)
}

/// TransformStream::Create(script_state, start, transform, flush, ...)
/// (transform_stream.cc:193-261, CreateTransformStream in the standard).
#[allow(clippy::too_many_arguments)]
fn CreateWithAlgorithms(
    i: &dyn ScriptInvocation,
    start_algorithm: StreamStartAlgorithm,
    transform_algorithm: StreamAlgorithm,
    flush_algorithm: StreamAlgorithm,
    writable_high_water_mark: f64,
    writable_size_algorithm: StrategySizeAlgorithm,
    readable_high_water_mark: f64,
    readable_size_algorithm: StrategySizeAlgorithm,
    abort: Rc<AbortController>,
) -> Result<Rc<TransformStream>, Value> {
    // 5. Let stream be ObjectCreate(the original value of TransformStream's
    //    prototype property).
    let stream = TransformStream::new();
    // 6. Let startPromise be a new promise.
    let start_promise = StreamPromiseResolver::Create(i).ok_or_else(|| i.Undefined())?;
    // 7. Perform ! InitializeTransformStream(stream, startPromise, ...).
    Initialize(
        i,
        &stream,
        &start_promise,
        writable_high_water_mark,
        writable_size_algorithm,
        readable_high_water_mark,
        readable_size_algorithm,
        abort,
    )?;
    // 8. Let controller be ObjectCreate(the original value of
    //    TransformStreamDefaultController's prototype property).
    let controller = TransformStreamDefaultController::new();
    // 9. Perform ! SetUpTransformStreamDefaultController(stream, controller,
    //    transformAlgorithm, flushAlgorithm).
    TransformStreamDefaultController::SetUp(&stream, &controller, transform_algorithm, flush_algorithm);
    // 10. Let startResult be the result of performing startAlgorithm.
    // 11. Resolve startPromise with startResult.
    let start_result = start_algorithm.Run(i)?;
    start_promise.ResolveWith(i, start_result.0);
    // 12. Return stream.
    Ok(stream)
}

/// TransformStream::Initialize (transform_stream.cc:752-831,
/// InitializeTransformStream in the standard).
#[allow(clippy::too_many_arguments)]
fn Initialize(
    i: &dyn ScriptInvocation,
    stream: &Rc<TransformStream>,
    start_promise: &Rc<StreamPromiseResolver>,
    writable_high_water_mark: f64,
    writable_size_algorithm: StrategySizeAlgorithm,
    readable_high_water_mark: f64,
    readable_size_algorithm: StrategySizeAlgorithm,
    abort: Rc<AbortController>,
) -> Result<(), Value> {
    let algorithm = |kind| {
        StreamAlgorithm::Native(Rc::new(DefaultAlgorithm {
            stream: Rc::downgrade(stream),
            kind,
        }))
    };
    // 1. Let startAlgorithm be an algorithm that returns startPromise.
    // 2-4. The sink's write, abort and close algorithms.
    // 5. Set stream.[[writable]] to ! CreateWritableStream(startAlgorithm,
    //    writeAlgorithm, closeAlgorithm, abortAlgorithm,
    //    writableHighWaterMark, writableSizeAlgorithm).
    let writable = writable_stream::CreateWithAlgorithms(
        i,
        StreamStartAlgorithm::ReturnPromise(start_promise.Promise()),
        algorithm(DefaultAlgorithmKind::SinkWrite),
        algorithm(DefaultAlgorithmKind::SinkClose),
        algorithm(DefaultAlgorithmKind::SinkAbort),
        writable_high_water_mark,
        writable_size_algorithm,
        abort,
    )?;
    *stream.writable.borrow_mut() = Some(writable);
    // 6-7. The source's pull and cancel algorithms.
    // 8. Set stream.[[readable]] to ! CreateReadableStream(startAlgorithm,
    //    pullAlgorithm, cancelAlgorithm, readableHighWaterMark,
    //    readableSizeAlgorithm).
    let readable = readable_stream::CreateWithAlgorithms(
        i,
        StreamStartAlgorithm::ReturnPromise(start_promise.Promise()),
        algorithm(DefaultAlgorithmKind::SourcePull),
        algorithm(DefaultAlgorithmKind::SourceCancel),
        readable_high_water_mark,
        readable_size_algorithm,
    )?;
    *stream.readable.borrow_mut() = Some(readable);
    // 9-10. Set stream.[[backpressure]] and
    //       stream.[[backpressureChangePromise]] to undefined, then perform !
    //       TransformStreamSetBackpressure(stream, true): [[backpressure]] is
    //       already true, so only the promise is created.
    stream.had_backpressure.set(true);
    *stream.backpressure_change_promise.borrow_mut() = StreamPromiseResolver::Create(i);
    // 11. Set stream.[[transformStreamController]] to undefined.
    Ok(())
}

/// TransformStream::Error (transform_stream.cc:833-844).
pub(super) fn Error(i: &dyn ScriptInvocation, stream: &Rc<TransformStream>, e: Value) {
    // 1. Perform ! ReadableStreamDefaultControllerError(stream.[[readable]].
    //    [[readableStreamController]], e).
    if let Some(readable_controller) = stream.GetReadableController() {
        ReadableStreamDefaultController::Error(i, &readable_controller, e.clone());
    }
    // 2. Perform ! TransformStreamErrorWritableAndUnblockWrite(stream, e).
    ErrorWritableAndUnblockWrite(i, stream, e);
}

/// TransformStream::ErrorWritableAndUnblockWrite (transform_stream.cc:
/// 846-866).
pub(super) fn ErrorWritableAndUnblockWrite(i: &dyn ScriptInvocation, stream: &Rc<TransformStream>, e: Value) {
    // 1. Perform ! TransformStreamDefaultControllerClearAlgorithms(
    //    stream.[[transformStreamController]]).
    if let Some(controller) = stream.Controller() {
        TransformStreamDefaultController::ClearAlgorithms(&controller);
    }
    // 2. Perform ! WritableStreamDefaultControllerErrorIfNeeded(
    //    stream.[[writable]].[[writableStreamController]], e).
    if let Some(writable_controller) = stream.Writable().and_then(|writable| writable.Controller()) {
        WritableStreamDefaultController::ErrorIfNeeded(i, &writable_controller, e);
    }
    // 3. If stream.[[backpressure]] is true, perform !
    //    TransformStreamSetBackpressure(stream, false).
    if stream.had_backpressure.get() {
        SetBackpressure(i, stream, false);
    }
}

/// TransformStream::SetBackpressure (transform_stream.cc:868-893).
fn SetBackpressure(i: &dyn ScriptInvocation, stream: &TransformStream, backpressure: bool) {
    // 2. If stream.[[backpressureChangePromise]] is not undefined, resolve
    //    stream.[[backpressureChangePromise]] with undefined.
    let previous = stream.backpressure_change_promise.borrow().clone();
    if let Some(previous) = previous {
        previous.Resolve(i);
    }
    // 3. Set stream.[[backpressureChangePromise]] to a new promise.
    *stream.backpressure_change_promise.borrow_mut() = StreamPromiseResolver::Create(i);
    // 4. Set stream.[[backpressure]] to backpressure.
    stream.had_backpressure.set(backpressure);
}

/// TransformStreamDefaultController (transform_stream_default_controller.h).
/// Its stream is a weak back pointer: the stream owns the controller.
pub struct TransformStreamDefaultController {
    controlled_transform_stream: RefCell<Weak<TransformStream>>,
    transform_algorithm: RefCell<Option<StreamAlgorithm>>,
    flush_algorithm: RefCell<Option<StreamAlgorithm>>,
}

impl ScriptNativeObject for TransformStreamDefaultController {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "TransformStreamDefaultController"
    }
    // TransformStreamDefaultController::Trace
    // (transform_stream_default_controller.cc:90-96).
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        for algorithm in [&self.transform_algorithm, &self.flush_algorithm] {
            if let Some(algorithm) = &*algorithm.borrow() {
                algorithm.VisitScriptValues(visit);
            }
        }
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Some(stream) = self.Stream() {
            visit(stream);
        }
    }
}

/// The transform algorithm of a transformer with no `transform` method
/// (transform_stream_default_controller.cc:101-140, DefaultTransformAlgorithm).
struct DefaultTransformAlgorithm {
    controller: Weak<TransformStreamDefaultController>,
}

impl NativeStreamAlgorithm for DefaultTransformAlgorithm {
    fn Run(&self, i: &dyn ScriptInvocation, argv: &[Value]) -> Option<ScriptPromise> {
        let controller = self.controller.upgrade()?;
        let chunk = argv.first().cloned().unwrap_or_else(|| i.Undefined());
        // a. Let result be TransformStreamDefaultControllerEnqueue(controller,
        //    chunk).
        match TransformStreamDefaultController::Enqueue(i, &controller, chunk) {
            // c. Otherwise, return a promise resolved with undefined.
            Ok(()) => ToResolvedUndefinedPromise(i),
            // b. If result is an abrupt completion, return a promise rejected
            //    with result.[[Value]].
            Err(e) => RejectedPromise(i, e),
        }
    }
}

impl TransformStreamDefaultController {
    fn new() -> Rc<Self> {
        Rc::new(Self {
            controlled_transform_stream: RefCell::new(Weak::new()),
            transform_algorithm: RefCell::new(None),
            flush_algorithm: RefCell::new(None),
        })
    }

    pub(super) fn Stream(&self) -> Option<Rc<TransformStream>> {
        self.controlled_transform_stream.borrow().upgrade()
    }

    /// The `desiredSize` attribute (transform_stream_default_controller.cc:
    /// 36-51).
    pub fn desiredSize(&self) -> Option<f64> {
        // 1. Let readableController be
        //    this.[[controlledTransformStream]].[[readable]].[[readableStreamController]].
        // 2. Return ! ReadableStreamDefaultControllerGetDesiredSize(
        //    readableController).
        self.Stream()?.GetReadableController()?.GetDesiredSize()
    }

    /// The `enqueue(chunk)` method (transform_stream_default_controller.cc:
    /// 53-69).
    pub fn enqueue(i: &dyn ScriptInvocation, controller: &Rc<Self>, chunk: Value) -> Result<(), Value> {
        // 1. Perform ? TransformStreamDefaultControllerEnqueue(this, chunk).
        Self::Enqueue(i, controller, chunk)
    }

    /// The `error(reason)` method (transform_stream_default_controller.cc:
    /// 71-82).
    pub fn error(i: &dyn ScriptInvocation, controller: &Rc<Self>, reason: Value) {
        // 1. Perform ! TransformStreamDefaultControllerError(this, reason).
        Self::Error(i, controller, reason);
    }

    /// The `terminate()` method (transform_stream_default_controller.cc:
    /// 84-88).
    pub fn terminate(i: &dyn ScriptInvocation, controller: &Rc<Self>) {
        // 1. Perform ! TransformStreamDefaultControllerTerminate(this).
        Self::Terminate(i, controller);
    }

    /// SetUpTransformStreamDefaultController
    /// (transform_stream_default_controller.cc:169-197).
    fn SetUp(
        stream: &Rc<TransformStream>,
        controller: &Rc<Self>,
        transform_algorithm: StreamAlgorithm,
        flush_algorithm: StreamAlgorithm,
    ) {
        // 3. Set controller.[[controlledTransformStream]] to stream.
        *controller.controlled_transform_stream.borrow_mut() = Rc::downgrade(stream);
        // 4. Set stream.[[transformStreamController]] to controller.
        *stream.transform_stream_controller.borrow_mut() = Some(controller.clone());
        // 5. Set controller.[[transformAlgorithm]] to transformAlgorithm.
        *controller.transform_algorithm.borrow_mut() = Some(transform_algorithm);
        // 6. Set controller.[[flushAlgorithm]] to flushAlgorithm.
        *controller.flush_algorithm.borrow_mut() = Some(flush_algorithm);
    }

    /// SetUpTransformStreamDefaultControllerFromTransformer
    /// (transform_stream_default_controller.cc:199-271): the controller's
    /// wrapper, which transformer.start() receives.
    fn SetUpFromTransformer(
        i: &dyn ScriptInvocation,
        stream: &Rc<TransformStream>,
        transformer: &Value,
    ) -> Result<Value, Value> {
        // 1. Let controller be ObjectCreate(the original value of
        //    TransformStreamDefaultController's prototype property).
        let controller = Self::new();
        let controller_value = i.NativeObjectValue(controller.clone());
        // 2-3. The transform algorithm: transformer.transform, or one that
        //      enqueues the chunk.
        let transform_method = ResolveMethod(i, transformer, "transform", "transformer.transform")?;
        let transform_algorithm = if i.IsUndefined(&transform_method) {
            StreamAlgorithm::Native(Rc::new(DefaultTransformAlgorithm {
                controller: Rc::downgrade(&controller),
            }))
        } else {
            CreateAlgorithmFromResolvedMethod(transformer, transform_method, controller_value.clone())
        };
        // 4. Let flushAlgorithm be ? CreateAlgorithmFromUnderlyingMethod(
        //    transformer, "flush", 0, « controller »).
        let flush_algorithm = CreateAlgorithmFromUnderlyingMethod(
            i,
            transformer,
            "flush",
            "transformer.flush",
            controller_value.clone(),
        )?;
        // 5. Perform ! SetUpTransformStreamDefaultController(stream,
        //    controller, transformAlgorithm, flushAlgorithm).
        Self::SetUp(stream, &controller, transform_algorithm, flush_algorithm);
        Ok(controller_value)
    }

    /// TransformStreamDefaultControllerClearAlgorithms
    /// (transform_stream_default_controller.cc:273-281).
    fn ClearAlgorithms(controller: &Self) {
        *controller.transform_algorithm.borrow_mut() = None;
        *controller.flush_algorithm.borrow_mut() = None;
    }

    /// TransformStreamDefaultControllerEnqueue
    /// (transform_stream_default_controller.cc:283-340).
    pub fn Enqueue(i: &dyn ScriptInvocation, controller: &Rc<Self>, chunk: Value) -> Result<(), Value> {
        // 1. Let stream be controller.[[controlledTransformStream]].
        let Some(stream) = controller.Stream() else {
            return Ok(());
        };
        // 2. Let readableController be
        //    stream.[[readable]].[[readableStreamController]].
        let Some(readable_controller) = stream.GetReadableController() else {
            return Ok(());
        };
        // 3. If ! ReadableStreamDefaultControllerCanCloseOrEnqueue(
        //    readableController) is false, throw a TypeError exception.
        if !ReadableStreamDefaultController::CanCloseOrEnqueue(&readable_controller) {
            return Err(i.TypeError(&Units(ReadableStreamDefaultController::EnqueueExceptionMessage(
                &readable_controller,
            ))));
        }
        // 4. Let enqueueResult be ReadableStreamDefaultControllerEnqueue(
        //    readableController, chunk).
        if let Err(e) = ReadableStreamDefaultController::Enqueue(i, &readable_controller, chunk) {
            // 5. If enqueueResult is an abrupt completion,
            //   a. Perform ! TransformStreamErrorWritableAndUnblockWrite(stream,
            //      enqueueResult.[[Value]]).
            ErrorWritableAndUnblockWrite(i, &stream, e);
            //   b. Throw stream.[[readable]].[[storedError]].
            return Err(stream
                .Readable()
                .map(|readable| readable.GetStoredError(i))
                .unwrap_or_else(|| i.Undefined()));
        }
        // 6. Let backpressure be ! ReadableStreamDefaultControllerHasBackpressure(
        //    readableController).
        let backpressure = ReadableStreamDefaultController::HasBackpressure(&readable_controller);
        // 7. If backpressure is not stream.[[backpressure]],
        if backpressure != stream.had_backpressure.get() {
            // a. Assert: backpressure is true.
            // b. Perform ! TransformStreamSetBackpressure(stream, true).
            SetBackpressure(i, &stream, true);
        }
        Ok(())
    }

    /// TransformStreamDefaultControllerError
    /// (transform_stream_default_controller.cc:342-351).
    pub fn Error(i: &dyn ScriptInvocation, controller: &Rc<Self>, e: Value) {
        // 1. Perform ! TransformStreamError(controller.
        //    [[controlledTransformStream]], e).
        if let Some(stream) = controller.Stream() {
            Error(i, &stream, e);
        }
    }

    /// TransformStreamDefaultControllerPerformTransform
    /// (transform_stream_default_controller.cc:353-380, with
    /// PerformTransformRejectFunction at 142-167).
    fn PerformTransform(i: &dyn ScriptInvocation, controller: &Rc<Self>, chunk: Value) -> Option<ScriptPromise> {
        if !i.ContextIsValid() {
            let error = i.TypeError(&Units("invalid realm"));
            Self::Error(i, controller, error);
            return None;
        }
        // 1. Let transformPromise be the result of performing
        //    controller.[[transformAlgorithm]], passing chunk.
        let algorithm = controller.transform_algorithm.borrow().clone();
        let transform_promise = match algorithm {
            Some(algorithm) => algorithm.Run(i, &[chunk]),
            None => ToResolvedUndefinedPromise(i),
        }?;
        // 2. Return the result of reacting to transformPromise with the
        //    following rejection steps given the argument r:
        let stream = controller.Stream()?;
        let rejected = stream.clone();
        ThenDerived(
            i,
            &transform_promise,
            vec![stream as Rc<dyn ScriptNativeObject>],
            |_, value| Ok(value),
            move |i, r| {
                // a. Perform ! TransformStreamError(controller.
                //    [[controlledTransformStream]], r).
                Error(i, &rejected, r.clone());
                i.TraceNativeObject(rejected.clone());
                // b. Throw r.
                Err(r)
            },
        )
    }

    /// TransformStreamDefaultControllerTerminate
    /// (transform_stream_default_controller.cc:382-410).
    pub fn Terminate(i: &dyn ScriptInvocation, controller: &Rc<Self>) {
        // 1. Let stream be controller.[[controlledTransformStream]].
        let Some(stream) = controller.Stream() else {
            return;
        };
        // 2. Let readableController be
        //    stream.[[readable]].[[readableStreamController]].
        // 3. If ! CanCloseOrEnqueue(readableController) is true, perform !
        //    ReadableStreamDefaultControllerClose(readableController).
        if let Some(readable_controller) = stream.GetReadableController() {
            if ReadableStreamDefaultController::CanCloseOrEnqueue(&readable_controller) {
                ReadableStreamDefaultController::Close(i, &readable_controller);
            }
        }
        // 4. Let error be a TypeError exception indicating that the stream
        //    has been terminated.
        let error = i.TypeError(&Units("The transform stream has been terminated"));
        // 5. Perform ! TransformStreamErrorWritableAndUnblockWrite(stream,
        //    error).
        ErrorWritableAndUnblockWrite(i, &stream, error);
    }
}
