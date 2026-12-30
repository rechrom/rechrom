//! Blink core/streams/miscellaneous_operations.cc and stream_algorithms.h
//! (Chromium 6c1d401f): the stream algorithms a controller runs (start,
//! pull, cancel, strategy size), PromiseCall, the queuing strategy
//! unpacking and high-water-mark validation, over the Window's ScriptState
//! invocation.
//!
//! Blink's algorithms are garbage-collected objects holding
//! TraceWrapperV8References; here they are values holding script `Value`s,
//! which their controller visits (ReadableStreamDefaultController::Trace).

use crate::script_value::value;
use interaction::script::{ScriptInvocation, ScriptPromise, Value};
#[cfg(rechrom_stream_pipes)]
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::HostValue;
#[cfg(rechrom_stream_pipes)]
use std::rc::Rc;

fn Units(message: &str) -> Vec<u16> {
    message.encode_utf16().collect()
}

/// ToResolvedUndefinedPromise (platform/bindings): a promise resolved with
/// undefined. `None` only when the realm cannot create a promise (the
/// context is being torn down).
pub fn ToResolvedUndefinedPromise(i: &dyn ScriptInvocation) -> Option<ScriptPromise> {
    i.PromiseResolve(i.Undefined()).ok()
}

/// ScriptPromise::Reject: a promise rejected with `e`.
pub fn RejectedPromise(i: &dyn ScriptInvocation, e: Value) -> Option<ScriptPromise> {
    let capability = i.NewPromiseCapability().ok()?;
    i.Call(&capability.reject, &i.Undefined(), &[e]).ok()?;
    Some(capability.promise)
}

/// PromiseCall (miscellaneous_operations.cc:411-437): call `method` on
/// `recv`; a thrown exception becomes a rejected promise, a returned value
/// a promise resolved with it (ScriptPromise::FromV8Value).
pub fn PromiseCall(
    i: &dyn ScriptInvocation,
    method: &Value,
    recv: &Value,
    argv: &[Value],
) -> Option<ScriptPromise> {
    // 4. Let returnValue be Call(F, V, args).
    match i.Call(method, recv, argv) {
        // 6. Otherwise, return a promise resolved with returnValue.[[Value]].
        Ok(result) => match i.PromiseResolve(result) {
            Ok(promise) => Some(promise),
            Err(e) => RejectedPromise(i, e),
        },
        // 5. If returnValue is an abrupt completion, return a promise
        //    rejected with returnValue.[[Value]].
        Err(e) => RejectedPromise(i, e),
    }
}

/// StreamAlgorithm (stream_algorithms.h): a controller's pull or cancel
/// algorithm.
#[derive(Clone)]
pub enum StreamAlgorithm {
    /// TrivialStreamAlgorithm (miscellaneous_operations.cc:80-87): a
    /// promise resolved with undefined.
    Trivial,
    /// JavaScriptStreamAlgorithmWithExtraArg (miscellaneous_operations.cc:
    /// 126-171): `method` called on the underlying object with the
    /// algorithm's argument followed by `extra_arg` (the controller).
    WithExtraArg {
        method: Value,
        recv: Value,
        extra_arg: Value,
    },
    /// JavaScriptStreamAlgorithmWithoutExtraArg (miscellaneous_operations.cc:
    /// 89-124): `method` called on the underlying object with the
    /// algorithm's arguments only (a WritableStream's close / abort).
    #[cfg(rechrom_stream_pipes)]
    WithoutExtraArg { method: Value, recv: Value },
    /// A native algorithm (TransformStream's default sink and source
    /// algorithms, the TransformStreamTransformer algorithms).
    #[cfg(rechrom_stream_pipes)]
    Native(Rc<dyn NativeStreamAlgorithm>),
}

/// A StreamAlgorithm subclass implemented natively (transform_stream.cc's
/// DefaultSink* / DefaultSource* / TransformAlgorithm / FlushAlgorithm and
/// transform_stream_default_controller.cc's DefaultTransformAlgorithm).
// Kept: StreamAlgorithm, a Blink virtual class with several native
// implementations in this module.
#[cfg(rechrom_stream_pipes)]
pub trait NativeStreamAlgorithm {
    /// StreamAlgorithm::Run. `None` only when the realm cannot create a
    /// promise.
    fn Run(&self, i: &dyn ScriptInvocation, argv: &[Value]) -> Option<ScriptPromise>;
    /// The algorithm's Member edges (its Trace).
    fn VisitNativeObjects(&self, _visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {}
}

impl StreamAlgorithm {
    /// StreamAlgorithm::Run.
    pub fn Run(&self, i: &dyn ScriptInvocation, argv: &[Value]) -> Option<ScriptPromise> {
        match self {
            Self::Trivial => ToResolvedUndefinedPromise(i),
            #[cfg(rechrom_stream_pipes)]
            Self::WithoutExtraArg { method, recv } => PromiseCall(i, method, recv, argv),
            #[cfg(rechrom_stream_pipes)]
            Self::Native(algorithm) => algorithm.Run(i, argv),
            Self::WithExtraArg {
                method,
                recv,
                extra_arg,
            } => {
                // 6.c.i. Let fullArgs be a List consisting of arg followed by
                //        the elements of extraArgs in order.
                let mut full_argv = argv.to_vec();
                full_argv.push(extra_arg.clone());
                // ii. Return ! PromiseCall(method, underlyingObject, fullArgs).
                PromiseCall(i, method, recv, &full_argv)
            }
        }
    }

    /// The algorithm's script values (its Trace).
    pub fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        if let Self::WithExtraArg {
            method,
            recv,
            extra_arg,
        } = self
        {
            visit(method.clone());
            visit(recv.clone());
            visit(extra_arg.clone());
        }
        #[cfg(rechrom_stream_pipes)]
        if let Self::WithoutExtraArg { method, recv } = self {
            visit(method.clone());
            visit(recv.clone());
        }
    }

    /// The algorithm's native Member edges (its Trace).
    #[cfg(rechrom_stream_pipes)]
    pub fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Self::Native(algorithm) = self {
            algorithm.VisitNativeObjects(visit);
        }
    }
}

/// StreamStartAlgorithm (stream_algorithms.h).
pub enum StreamStartAlgorithm {
    /// TrivialStartAlgorithm (miscellaneous_operations.cc:247-252).
    Trivial,
    /// JavaScriptStreamStartAlgorithm (miscellaneous_operations.cc:210-245):
    /// CallOrNoop1(underlyingSource, "start", controller).
    JavaScript {
        recv: Value,
        method_name_for_error: &'static str,
        controller: Value,
    },
    /// TransformStream::ReturnStartPromiseAlgorithm (transform_stream.cc:
    /// 287-305): the TransformStream's start promise.
    #[cfg(rechrom_stream_pipes)]
    ReturnPromise(ScriptPromise),
}

impl StreamStartAlgorithm {
    /// StreamStartAlgorithm::Run: the start promise, or the exception the
    /// start method threw (Blink's empty promise with a pending exception).
    pub fn Run(&self, i: &dyn ScriptInvocation) -> Result<ScriptPromise, Value> {
        let result = match self {
            #[cfg(rechrom_stream_pipes)]
            Self::ReturnPromise(promise) => return Ok(promise.clone()),
            Self::Trivial => i.Undefined(),
            Self::JavaScript {
                recv,
                method_name_for_error,
                controller,
            } => CallOrNoop1(i, recv, "start", method_name_for_error, controller.clone())?,
        };
        // ScriptPromise<IDLUndefined>::FromV8Value.
        i.PromiseResolve(result)
    }
}

/// StrategySizeAlgorithm (stream_algorithms.h).
#[derive(Clone)]
pub enum StrategySizeAlgorithm {
    /// DefaultSizeAlgorithm (miscellaneous_operations.cc:33-38): 1.
    Default,
    /// JavaScriptSizeAlgorithm (miscellaneous_operations.cc:40-78): the
    /// strategy's size function.
    JavaScript(Value),
}

impl StrategySizeAlgorithm {
    /// StrategySizeAlgorithm::Run: the chunk's size, or the exception the
    /// size function or the number conversion threw.
    pub fn Run(&self, i: &dyn ScriptInvocation, chunk: &Value) -> Result<f64, Value> {
        match self {
            Self::Default => Ok(1.0),
            Self::JavaScript(function) => {
                // 3.a. Return ? Call(size, undefined, « chunk »).
                let result = i.Call(function, &i.Undefined(), &[chunk.clone()])?;
                // EnqueueValueWithSize 2. Let size be ? ToNumber(size).
                i.ToNumber(&result)
            }
        }
    }

    pub fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        if let Self::JavaScript(function) = self {
            visit(function.clone());
        }
    }
}

/// ResolveMethod (miscellaneous_operations.cc:287-315): `object[method_name]`,
/// which must be a function or undefined.
pub fn ResolveMethod(
    i: &dyn ScriptInvocation,
    object: &Value,
    method_name: &str,
    name_for_error: &str,
) -> Result<Value, Value> {
    // 5. Let method be ? GetV(underlyingObject, methodName).
    let method = i.Get(object, method_name)?;
    // 6.a. If ! IsCallable(method) is false, throw a TypeError exception.
    if !i.IsCallable(&method) && !i.IsUndefined(&method) {
        return Err(i.TypeError(&Units(&format!(
            "{name_for_error} must be a function or undefined"
        ))));
    }
    Ok(method)
}

/// CreateAlgorithmFromUnderlyingMethod (miscellaneous_operations.cc:258-285)
/// with an extra argument (the controller).
pub fn CreateAlgorithmFromUnderlyingMethod(
    i: &dyn ScriptInvocation,
    underlying_object: &Value,
    method_name: &str,
    method_name_for_error: &str,
    extra_arg: Value,
) -> Result<StreamAlgorithm, Value> {
    let method = ResolveMethod(i, underlying_object, method_name, method_name_for_error)?;
    if i.IsUndefined(&method) {
        // 7. Return an algorithm which returns a promise resolved with
        //    undefined.
        return Ok(StreamAlgorithm::Trivial);
    }
    // CreateAlgorithmFromResolvedMethod (miscellaneous_operations.cc:317-338).
    Ok(StreamAlgorithm::WithExtraArg {
        method,
        recv: underlying_object.clone(),
        extra_arg,
    })
}

/// CreateAlgorithmFromUnderlyingMethod (miscellaneous_operations.cc:258-285)
/// with no extra argument (`extra_arg` empty: a WritableStream's close and
/// abort algorithms).
#[cfg(rechrom_stream_pipes)]
pub fn CreateAlgorithmFromUnderlyingMethodWithoutExtraArg(
    i: &dyn ScriptInvocation,
    underlying_object: &Value,
    method_name: &str,
    method_name_for_error: &str,
) -> Result<StreamAlgorithm, Value> {
    let method = ResolveMethod(i, underlying_object, method_name, method_name_for_error)?;
    if i.IsUndefined(&method) {
        return Ok(StreamAlgorithm::Trivial);
    }
    Ok(StreamAlgorithm::WithoutExtraArg {
        method,
        recv: underlying_object.clone(),
    })
}

/// CreateAlgorithmFromResolvedMethod (miscellaneous_operations.cc:317-338)
/// with an extra argument: `method`, already resolved and callable.
#[cfg(rechrom_stream_pipes)]
pub fn CreateAlgorithmFromResolvedMethod(
    underlying_object: &Value,
    method: Value,
    extra_arg: Value,
) -> StreamAlgorithm {
    StreamAlgorithm::WithExtraArg {
        method,
        recv: underlying_object.clone(),
        extra_arg,
    }
}

/// CallOrNoop1 (miscellaneous_operations.cc:382-409): call
/// `object[method_name](arg0)` when the method exists.
pub fn CallOrNoop1(
    i: &dyn ScriptInvocation,
    object: &Value,
    method_name: &str,
    name_for_error: &str,
    arg0: Value,
) -> Result<Value, Value> {
    // 4. Let method be ? GetV(O, P).
    let method = ResolveMethod(i, object, method_name, name_for_error)?;
    // 5. If method is undefined, return undefined.
    if i.IsUndefined(&method) {
        return Ok(i.Undefined());
    }
    // 6. Return ? Call(method, O, args).
    i.Call(&method, object, &[arg0])
}

/// ValidateAndNormalizeHighWaterMark (miscellaneous_operations.cc:439-454).
pub fn ValidateAndNormalizeHighWaterMark(
    i: &dyn ScriptInvocation,
    high_water_mark: f64,
) -> Result<f64, Value> {
    // 2. If highWaterMark is NaN or highWaterMark < 0, throw a RangeError
    //    exception.
    if high_water_mark.is_nan() || high_water_mark < 0.0 {
        return Err(i.RangeError(&Units(
            "A queuing strategy's highWaterMark property must be a nonnegative, non-NaN number",
        )));
    }
    // 3. Return highWaterMark.
    Ok(high_water_mark)
}

/// MakeSizeAlgorithmFromSizeFunction (miscellaneous_operations.cc:456-477).
pub fn MakeSizeAlgorithmFromSizeFunction(
    i: &dyn ScriptInvocation,
    size: &Value,
) -> Result<StrategySizeAlgorithm, Value> {
    // 1. If size is undefined, return an algorithm that returns 1.
    if i.IsUndefined(size) {
        return Ok(StrategySizeAlgorithm::Default);
    }
    // 2. If ! IsCallable(size) is false, throw a TypeError exception.
    if !i.IsCallable(size) {
        return Err(i.TypeError(&Units(
            "A queuing strategy's size property must be a function",
        )));
    }
    // 3. Return an algorithm that performs ? Call(size, undefined, « chunk »).
    Ok(StrategySizeAlgorithm::JavaScript(size.clone()))
}

/// ScriptValueToObject (miscellaneous_operations.cc:483-498): undefined
/// becomes a new empty object, anything else ToObject. ToObject throws for
/// null; any other primitive is kept as the receiver its property reads
/// (GetV) and method calls use, which performs the same ToObject per access.
pub fn ScriptValueToObject(i: &dyn ScriptInvocation, v: Value) -> Result<Value, Value> {
    // All the object parameters in the standard are default-initialised to
    // an empty object.
    if i.IsUndefined(&v) {
        return Ok(value(HostValue::Record(Vec::new())));
    }
    if i.IsNull(&v) {
        return Err(i.TypeError(&Units("Cannot convert undefined or null to object")));
    }
    Ok(v)
}

/// StrategyUnpacker (miscellaneous_operations.cc:500-561): a queuing
/// strategy's `size` and `highWaterMark`, read once.
pub struct StrategyUnpacker {
    size: Value,
    high_water_mark: Value,
}

impl StrategyUnpacker {
    pub fn new(i: &dyn ScriptInvocation, strategy: Value) -> Result<Self, Value> {
        let strategy = ScriptValueToObject(i, strategy)?;
        // 2. Let size be ? GetV(strategy, "size").
        let size = i.Get(&strategy, "size")?;
        // 3. Let highWaterMark be ? GetV(strategy, "highWaterMark").
        let high_water_mark = i.Get(&strategy, "highWaterMark")?;
        Ok(Self {
            size,
            high_water_mark,
        })
    }

    /// StrategyUnpacker::MakeSizeAlgorithm.
    pub fn MakeSizeAlgorithm(&self, i: &dyn ScriptInvocation) -> Result<StrategySizeAlgorithm, Value> {
        MakeSizeAlgorithmFromSizeFunction(i, &self.size)
    }

    /// StrategyUnpacker::GetHighWaterMark: `default_value` when undefined,
    /// otherwise ToNumber, then ValidateAndNormalizeHighWaterMark.
    pub fn GetHighWaterMark(&self, i: &dyn ScriptInvocation, default_value: f64) -> Result<f64, Value> {
        if i.IsUndefined(&self.high_water_mark) {
            return Ok(default_value);
        }
        let high_water_mark = i.ToNumber(&self.high_water_mark)?;
        ValidateAndNormalizeHighWaterMark(i, high_water_mark)
    }

    /// StrategyUnpacker::IsSizeUndefined.
    pub fn IsSizeUndefined(&self, i: &dyn ScriptInvocation) -> bool {
        i.IsUndefined(&self.size)
    }
}
