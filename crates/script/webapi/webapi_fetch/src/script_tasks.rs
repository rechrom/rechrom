//! ScriptPromiseResolver steps shared by the Window members whose promises
//! settle in a later task or after an abort algorithm (core/scheduler's
//! DOMTask, modules/locks' LockRequestImpl, modules/permissions and
//! modules/quota's mojo replies): a resolver is the promise capability's
//! resolving functions, held by the native request until it settles.

use javascript::javascript_runtime::{
    HostResult, HostValue, JavaScriptExceptionKind, JavaScriptFunction, JavaScriptHostRuntime,
    JavaScriptPromiseCapability,
};
use webapi_bindings::idl::{IDLException, IDLResult, ScriptException};

/// A new ScriptPromiseResolver in the current realm.
pub(crate) fn NewResolver(runtime: &mut dyn JavaScriptHostRuntime) -> IDLResult<JavaScriptPromiseCapability> {
    runtime.NewPromiseCapability().map_err(|exception| {
        IDLException::Script(ScriptException {
            thrown: None,
            exception: Some(exception),
        })
    })
}

/// ScriptPromiseResolver::Resolve / Reject: call the resolving function
/// with `value` (a second settlement is a no-op, as for the resolver). An
/// exception it throws is reported.
pub(crate) fn Settle(runtime: &mut dyn JavaScriptHostRuntime, function: &JavaScriptFunction, value: HostValue) {
    let result = runtime.CallValue(
        &HostValue::JavaScriptFunction(function.clone()),
        &HostValue::default(),
        &[value],
    );
    if let Some(thrown) = result.thrown {
        runtime.ReportException(&thrown);
    }
}

/// The value a call threw (v8::TryCatch::Exception), if it threw: the
/// thrown value, or a new error of an engine exception's kind.
pub(crate) fn Thrown(runtime: &mut dyn JavaScriptHostRuntime, result: &HostResult) -> Option<HostValue> {
    if let Some(thrown) = &result.thrown {
        return Some(thrown.clone());
    }
    result
        .exception
        .as_ref()
        .map(|exception| runtime.NewError(exception.kind, &exception.message))
}

/// A promise rejected with a new TypeError (V8ThrowException::
/// CreateTypeError), for the promise-returning members that reject.
pub(crate) fn RejectedTypeError(runtime: &mut dyn JavaScriptHostRuntime, message: &str) -> IDLResult<HostValue> {
    crate::promise::Rejected(runtime, JavaScriptExceptionKind::kTypeError, message)
}
