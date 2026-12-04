//! DOMException throw records (moved from `DOMJavaScriptBindings::popup_error`
//! in crates/script/webapi/webapi/src/dom_bindings.rs). The DOM bindings map their
//! engine's exception kind to the DOMException name; this builds the
//! `{exceptionName, message}` record the bootstrap's host-call wrapper turns
//! into a thrown DOMException (Blink ExceptionState::ThrowDOMException,
//! bindings/core/v8/exception_state.cc).

use javascript::javascript_runtime::{HostResult, HostValue};

pub fn DOMExceptionRecord(name: &str, message: &str) -> HostResult {
    crate::host_result::value(HostValue::Record(vec![
        ("exceptionName".into(), HostValue::String(name.into())),
        ("message".into(), HostValue::String(message.into())),
    ]))
}
