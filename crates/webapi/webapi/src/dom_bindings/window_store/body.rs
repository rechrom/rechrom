//! The Window's routing of the fetch area's Blob, File, FormData, URL,
//! URLSearchParams, Request and Response interfaces
//! (`webapi_fetch::body_bindings::DispatchBody`): the realm services their
//! members borrow (intrinsic JSON, the DOMException factory, the random
//! source, the Document's base URL) and FormData's constructor, a host
//! member over the Page's form construction door
//! (FormData::Create(form, submitter), core/html/forms/form_data.cc).
use super::*;
use interaction::dispatch::core::fileapi::{
    form_data::FormData, form_data_object::FormDataObject,
};
use webapi_bindings::idl::IDLOperation;
use webapi_fetch::promise::ScriptJSON;

/// v8::JSON::Parse / Stringify over the realm's intrinsic JSON functions,
/// captured by the bootstrap before author script runs.
pub(in crate::dom_bindings) struct RealmJSON {
    pub(super) parse: Option<JavaScriptFunction>,
    pub(super) stringify: Option<JavaScriptFunction>,
}

impl RealmJSON {
    fn Call(
        function: &Option<JavaScriptFunction>,
        runtime: &mut dyn JavaScriptHostRuntime,
        argument: HostValue,
    ) -> HostResult {
        match function {
            Some(function) => runtime.CallValue(
                &HostValue::JavaScriptFunction(function.clone()),
                &HostValue::default(),
                &[argument],
            ),
            None => HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "the realm's JSON functions are unavailable",
            ),
        }
    }
}

impl ScriptJSON for RealmJSON {
    fn ParseJSON(&self, runtime: &mut dyn JavaScriptHostRuntime, text: &str) -> HostResult {
        Self::Call(&self.parse, runtime, HostValue::String(text.to_owned()))
    }
    fn StringifyJSON(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        value: &HostValue,
    ) -> HostResult {
        let mut result = Self::Call(&self.stringify, runtime, value.clone());
        // The serialized string crosses as a string value, not as a script
        // value handle.
        if let HostValue::JavaScriptValue(_) = &result.value {
            if let Some(units) = runtime.PrimitiveString(&result.value) {
                result.value = HostValue::String16(units);
            }
        }
        result
    }
}

/// base::RandBytes.
pub(super) fn RandomBytes(bytes: &mut [u8]) {
    getrandom::fill(bytes).expect("the platform random source");
}

impl WindowWrapperStore {
    /// ExecutionContext::BaseURL: the Window's Document's base URL.
    pub(super) fn BaseURL(&self) -> String {
        self.document
            .borrow()
            .upgrade()
            .map(|document| document.borrow().GetDocument().BaseURL().AsStr().to_owned())
            .unwrap_or_default()
    }

    /// One generated member of Blob, File, FormData, URL, URLSearchParams,
    /// Request or Response on wrapper `receiver` (0 for a constructor or
    /// static operation), in the current script invocation.
    pub(super) fn DispatchBodyGenerated(
        &self,
        interface: &str,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Option<HostResult> {
        if self.destroyed.get() {
            return Some(HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "the Window execution context is destroyed",
            ));
        }
        if interface == "FormData" && operation == IDLOperation::Construct {
            return Some(self.ConstructFormData(args, runtime));
        }
        let json = self.ScriptJSON();
        let base_url = self.BaseURL();
        webapi_fetch::body_bindings::DispatchBody(
            webapi_fetch::body_bindings::BodyBindingContext {
                store: self,
                runtime,
                json: &json,
                exception: &*self.exception,
                random_bytes: &RandomBytes,
                base_url: &base_url,
            },
            interface,
            receiver,
            operation,
            member,
            args,
        )
    }

    /// FormData(optional HTMLFormElement form, optional HTMLElement?
    /// submitter) (form_data.cc:85-120): an empty entry list, or the form's
    /// constructed entry list through the Page's form construction door.
    /// The facade checked the brands of `form` and `submitter`
    /// (`PrepareFetchMember`); they arrive as node wrapper ids.
    fn ConstructFormData(
        &self,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        use interaction::dispatch::core::fileapi::form_data_object::FormDataConstructionError;
        let node = |value: Option<&HostValue>| match value {
            Some(HostValue::Object(object)) => Some(object.id),
            _ => None,
        };
        let data = match node(args.first()) {
            None => Ok(FormDataObject::new(FormData::default())),
            Some(form) => {
                let constructor = self.form_data_constructor.borrow().clone();
                match constructor {
                    Some(constructor) => constructor(form, node(args.get(1)), runtime),
                    None => Err(FormDataConstructionError::InvalidState(
                        "FormData construction service is unavailable.",
                    )),
                }
            }
        };
        match data {
            Ok(data) => {
                let id = self.EnsureObject(data.clone());
                self.Trace(data);
                HostResult {
                    value: self.NativeValue(id),
                    ..Default::default()
                }
            }
            Err(error) => webapi_html::form_data::ConstructionFailure(error, &*self.exception),
        }
    }
}
