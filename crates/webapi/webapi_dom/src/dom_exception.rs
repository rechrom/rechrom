//! The DOM engine's exception kinds as thrown DOMExceptions (moved from
//! `DOMJavaScriptBindings::popup_error` and `RangeError` in
//! crates/webapi/webapi/src/dom_bindings.rs). Blink core/dom throws through
//! ExceptionState::ThrowDOMException with a DOMExceptionCode
//! (core/dom/dom_exception.cc); kinds without a DOMException name become a
//! TypeError, as before.

use javascript::javascript_runtime::HostResult;

/// The DOMException name of a DOM engine exception kind, or `None` when the
/// kind is thrown as a TypeError.
pub fn DOMExceptionName(kind: dom::error::DOMExceptionKind) -> Option<&'static str> {
    Some(match kind {
        dom::error::DOMExceptionKind::NotSupportedError => "NotSupportedError",
        dom::error::DOMExceptionKind::InvalidNodeType => "InvalidNodeTypeError",
        dom::error::DOMExceptionKind::IndexSizeError => "IndexSizeError",
        dom::error::DOMExceptionKind::NotFoundError => "NotFoundError",
        dom::error::DOMExceptionKind::InvalidStateError => "InvalidStateError",
        dom::error::DOMExceptionKind::HierarchyRequestError => "HierarchyRequestError",
        _ => return None,
    })
}

/// Throw `error` to script: a DOMException record for named kinds,
/// otherwise a TypeError carrying the engine's message.
pub fn ThrowDOMException(error: &dom::error::DOMException) -> HostResult {
    match DOMExceptionName(error.kind) {
        Some(name) => webapi_bindings::dom_exception::DOMExceptionRecord(name, error.message),
        None => webapi_bindings::host_result::type_error(error.message),
    }
}

/// Range boundary errors (core/dom/range.cc) throw through the same mapping.
pub fn ThrowRangeError(error: dom::DOMRangeError) -> HostResult {
    ThrowDOMException(&dom::error::DOMException::from(error))
}
