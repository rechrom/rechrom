//! FormData construction failures (Blink core/html/forms/form_data.cc
//! FormData::Create). FormData's operations are its generated binding in
//! the fetch area (`webapi_fetch::form_data`, where the BodyInit unions
//! brand-test it); its constructor is a host member the facade answers
//! through the HTMLFormElement construction door
//! ([`crate::doors::FormDataConstructor`]).

use interaction::dispatch::core::fileapi::form_data_object::FormDataConstructionError;
use javascript::javascript_runtime::{HostResult, HostValue, JavaScriptExceptionKind};

/// The FormData constructor's exception for a failed construction.
pub fn ConstructionFailure(
    error: FormDataConstructionError,
    exception: &dyn Fn(&str, &str) -> HostValue,
) -> HostResult {
    match error {
        FormDataConstructionError::TypeError(message) => {
            HostResult::Failure(JavaScriptExceptionKind::kTypeError, message)
        }
        FormDataConstructionError::NotFound(message) => HostResult {
            thrown: Some(exception("NotFoundError", message)),
            ..Default::default()
        },
        FormDataConstructionError::InvalidState(message) => HostResult {
            thrown: Some(exception("InvalidStateError", message)),
            ..Default::default()
        },
    }
}
