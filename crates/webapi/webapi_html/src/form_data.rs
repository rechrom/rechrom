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

/// FormData(optional HTMLFormElement form, optional HTMLElement? submitter)
/// (form_data.cc:85-120, moved from the facade's Window store): an empty
/// entry list, or the form's constructed entry list through the Page's
/// form construction door. The facade checked the brands of `form` and
/// `submitter`; they arrive as node wrapper ids.
pub fn ConstructFormData(
    store: &impl webapi_bindings::wrapper_store::NativeObjectStore<
        Native = dyn interaction::dispatch::bindings::script_invocation::ScriptNativeObject,
    >,
    constructor: Option<crate::doors::FormDataConstructor>,
    args: &[HostValue],
    runtime: &mut dyn javascript::javascript_runtime::JavaScriptHostRuntime,
) -> HostResult {
    use interaction::dispatch::core::fileapi::{
        form_data::FormData, form_data_object::FormDataObject,
    };
    let node = |value: Option<&HostValue>| match value {
        Some(HostValue::Object(object)) => Some(object.id),
        _ => None,
    };
    let data = match node(args.first()) {
        None => Ok(FormDataObject::new(FormData::default())),
        Some(form) => match constructor {
            Some(constructor) => constructor(form, node(args.get(1)), runtime),
            None => Err(FormDataConstructionError::InvalidState(
                "FormData construction service is unavailable.",
            )),
        },
    };
    match data {
        Ok(data) => {
            let id = store.EnsureObject(data.clone());
            store.Trace(data);
            HostResult {
                value: store.NativeValue(id),
                ..Default::default()
            }
        }
        Err(error) => {
            ConstructionFailure(error, &|name, message| store.Exception(name, message))
        }
    }
}
