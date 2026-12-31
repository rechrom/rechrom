//! Selection of the native implementation of the generated Blob, File,
//! FormData, URL, URLSearchParams, Request and Response interfaces (wave
//! B3, routed). The facade recognises their generated
//! members on wrappers of the Window's store (`bindings::ReceiverInterface`
//! answers their native objects' interfaces) and call [`DispatchBody`]
//! from its prepared continuation, which lends the realm runtime: Blob and
//! Body members settle promises, Response.json serializes and Body.json
//! parses JSON through the facade's [`ScriptJSON`].

use javascript::javascript_runtime::{
    HostObjectId, HostResult, HostValue, JavaScriptHostRuntime,
};
use webapi_bindings::idl::IDLOperation;

use crate::blob::BlobBinding;
use crate::body::ScriptStateScope;
use crate::dom_url::URLBinding;
use crate::form_data::FormDataBinding;
use crate::promise::ScriptJSON;
use crate::request::RequestBinding;
use crate::response::ResponseBinding;
use crate::wrapper_store::FetchBindingsHost;

/// Whether `interface` is one of the interfaces [`DispatchBody`] selects.
pub fn IsBody(interface: &str) -> bool {
    matches!(
        interface,
        "Blob" | "File" | "FormData" | "URL" | "URLSearchParams" | "Request" | "Response"
    )
}

/// What the members of these interfaces borrow from the facade besides
/// the wrapper store.
pub struct BodyBindingContext<'a> {
    pub store: &'a dyn FetchBindingsHost,
    pub runtime: &'a mut dyn JavaScriptHostRuntime,
    /// v8::JSON::Parse / Stringify in the realm.
    pub json: &'a dyn ScriptJSON,
    pub stream_context: &'a dyn Fn() -> crate::response::StreamContext,
    /// The DOMException factory (name, message).
    pub exception: &'a dyn Fn(&str, &str) -> HostValue,
    /// The cryptographic random source (base::RandBytes).
    pub random_bytes: &'a dyn Fn(&mut [u8]),
    /// ExecutionContext::BaseURL (the Document's base URL).
    pub base_url: &'a str,
    /// The Window's ScriptState invocation over the call's runtime (the
    /// body stream's algorithms).
    pub script: ScriptStateScope<'a>,
}

/// Dispatch `member` of `interface` on wrapper `receiver` (0 for a
/// constructor or static operation). A File receiver's Blob members go to
/// Blob. FormData's constructor is a host member (`None`: the facade's
/// form construction door constructs it). `None` when the interface binds no
/// such member for `operation`.
pub fn DispatchBody(
    context: BodyBindingContext<'_>,
    interface: &str,
    receiver: HostObjectId,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    use crate::idl;
    let BodyBindingContext {
        store,
        runtime,
        json,
        exception,
        random_bytes,
        base_url,
        script,
        stream_context,
    } = context;
    match interface {
        "Blob" | "File" => {
            let mut binding = BlobBinding {
                store,
                runtime,
                exception,
                receiver,
            };
            if interface == "File" {
                if let Some(result) = idl::DispatchFile(&mut binding, operation, member, arguments) {
                    return Some(result);
                }
                if operation == IDLOperation::Construct {
                    return None;
                }
            }
            idl::DispatchBlob(&mut binding, operation, member, arguments)
        }
        "FormData" => idl::DispatchFormData(
            &mut FormDataBinding { store, receiver },
            operation,
            member,
            arguments,
        ),
        "URL" | "URLSearchParams" => {
            let mut binding = URLBinding {
                store,
                random_bytes,
                receiver,
            };
            if interface == "URL" {
                idl::DispatchURL(&mut binding, operation, member, arguments)
            } else {
                idl::DispatchURLSearchParams(&mut binding, operation, member, arguments)
            }
        }
        "Request" => idl::DispatchRequest(
            &mut RequestBinding {
                store,
                runtime,
                json,
                exception,
                random_bytes,
                base_url,
                script,
                receiver,
            },
            operation,
            member,
            arguments,
        ),
        "Response" => idl::DispatchResponse(
            &mut ResponseBinding {
                stream_context,
                store,
                runtime,
                json,
                exception,
                random_bytes,
                base_url,
                script,
                receiver,
            },
            operation,
            member,
            arguments,
        ),
        _ => None,
    }
}
