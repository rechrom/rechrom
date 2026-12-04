//! HostResult builders shared by the Window and DOM bindings (moved from
//! crates/script/webapi/webapi/src/window_bindings.rs and the associated helpers of
//! `DOMJavaScriptBindings` in dom_bindings.rs). Blink's counterpart is
//! V8SetReturnValue* (bindings/core/v8/v8_binding_for_core.h).

use javascript::javascript_runtime::{
    HostMethodRef, HostObjectRef, HostResult, HostValue, JavaScriptExceptionKind,
};

pub fn value(value: HostValue) -> HostResult {
    HostResult {
        value,
        ..Default::default()
    }
}
pub fn object(id: u64) -> HostResult {
    value(HostValue::Object(HostObjectRef { id }))
}
pub fn string(text: impl Into<String>) -> HostResult {
    value(HostValue::String(text.into()))
}
pub fn number(n: f64) -> HostResult {
    value(HostValue::Number(n))
}
pub fn method(receiver: u64, name: &str) -> HostResult {
    value(HostValue::Method(HostMethodRef {
        receiver,
        name: name.into(),
    }))
}
pub fn unhandled() -> HostResult {
    HostResult {
        handled: false,
        ..Default::default()
    }
}
pub fn type_error(message: &str) -> HostResult {
    HostResult::Failure(JavaScriptExceptionKind::kTypeError, message)
}

/// ToResolvedPromise (Blink bindings/core/v8/script_promise.h) of a
/// promise-returning member whose implementation answered its value
/// synchronously: a promise resolved with `result`'s value in the current
/// realm. An unhandled result, an exception or a DOMException record stays
/// as it is; the generated wrapper turns those into a rejected promise
/// (Web IDL 3.7.7, `idlRejected`).
pub fn ToResolvedPromise(
    result: HostResult,
    runtime: &mut dyn javascript::javascript_runtime::JavaScriptHostRuntime,
) -> HostResult {
    let record = matches!(&result.value, HostValue::Record(fields)
        if fields.iter().any(|(key, _)| key == "exceptionName"));
    if !result.handled || result.thrown.is_some() || result.exception.is_some() || record {
        return result;
    }
    runtime.PromiseResolve(&result.value)
}
