//! FormData bindings (Blink core/html/forms/form_data.cc), moved from the
//! FormData arm of
//! crates/webapi/webapi/src/dom_bindings/abort_signals/form_data.rs. The
//! canonical entry list and File owners are Interaction's
//! `fileapi::form_data` / `form_data_object`, shared by form construction,
//! formdata dispatch and navigation. The facade keeps the wrapper store,
//! the File wrappers (`NativeFormFile`), FormDataEvent construction and the
//! HTMLFormElement constructor door ([`crate::doors::FormDataConstructor`]).

use std::sync::Arc;

use interaction::dispatch::core::fileapi::{
    file::File,
    form_data::EntryValue,
    form_data_object::{FormDataConstructionError, FormDataObject},
};
use javascript::javascript_runtime::{
    HostResult, HostValue, JavaScriptExceptionKind, JavaScriptNull,
};

/// The facade's File wrapper projection as FormData sees it.
pub trait FormDataBindings {
    /// The script value of an entry value (a string, or the File's wrapper).
    fn FormValue(&self, entry: EntryValue) -> HostValue;
    /// The File a script value wraps.
    fn FileFromValue(&self, value: &HostValue) -> Option<Arc<File>>;
}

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

/// The FormData operations (`__formDataBrand`, get, getAll, has, delete,
/// append, set, the File append/set forms and the iterator's entry read)
/// on `data`. `None` is an illegal invocation; the facade then throws and
/// does not retrace.
pub fn InvokeFormDataMember(
    bindings: &dyn FormDataBindings,
    data: &FormDataObject,
    member: &str,
    args: &[HostValue],
) -> Option<HostValue> {
    let text = |n: usize| match args.get(n) {
        Some(HostValue::String(text)) => text.clone(),
        Some(HostValue::String16(text)) => String::from_utf16_lossy(text),
        _ => String::new(),
    };
    let name = text(0);
    Some(match member {
        "__formDataBrand" => HostValue::default(),
        "__formDataGet" => data
            .Read(|d| d.Get(&name))
            .map(|v| bindings.FormValue(v))
            .unwrap_or(HostValue::Null(JavaScriptNull)),
        "__formDataGetAll" => HostValue::Array(
            data.Read(|d| d.GetAll(&name))
                .into_iter()
                .map(|v| bindings.FormValue(v))
                .collect(),
        ),
        "__formDataHas" => HostValue::Boolean(data.Read(|d| d.Has(&name))),
        "__formDataDelete" => {
            data.Mutate(|d| d.Delete(&name));
            HostValue::default()
        }
        "__formDataAppend" => {
            data.Mutate(|d| d.AppendString(name, text(1)));
            HostValue::default()
        }
        "__formDataSet" => {
            data.Mutate(|d| d.Set(name, EntryValue::String(text(1))));
            HostValue::default()
        }
        "__formDataAppendFile" | "__formDataSetFile" => {
            let file = args.get(1).and_then(|v| bindings.FileFromValue(v))?;
            let filename = matches!(args.get(2), Some(HostValue::Boolean(true))).then(|| text(3));
            data.Mutate(|d| {
                if member == "__formDataSetFile" {
                    d.SetFileWithFilename(name, file.clone(), filename)
                } else {
                    d.AppendFileWithFilename(name, file.clone(), filename)
                }
            });
            HostValue::default()
        }
        "__formDataEntryAt" => {
            let index = match args.first() {
                Some(HostValue::Number(n)) => *n as usize,
                _ => return None,
            };
            data.Read(|d| d.EntryAt(index))
                .map(|(name, v)| HostValue::Array(vec![HostValue::String(name), bindings.FormValue(v)]))
                .unwrap_or(HostValue::Null(JavaScriptNull))
        }
        _ => return None,
    })
}
