//! HostResult builders shared by the Window and DOM bindings (moved from
//! crates/webapi/webapi/src/window_bindings.rs and the associated helpers of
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
