//! The host calls of this area's generated interfaces (AbortController,
//! AbortSignal, Trusted Types, the Navigation API, XMLHttpRequest, the
//! body interfaces, MessagePort, ...): a generated getter
//! (`__domAttributeGetter`) or a setter, operation, constructor or static
//! operation member function's typed call (`webapi_bindings::
//! wrapper_store::GeneratedCall`), and FormData's constructor argument
//! conversion. The facade runs the read call as a continuation in the
//! Window store that owns the receiver: AbortSignal's algorithms dispatch
//! `abort` events and Trusted Types policies call author callbacks, so the
//! native runs with the current script invocation once the bindings borrow
//! is released.

use javascript::javascript_runtime::{HostCall, HostValue, JavaScriptNull};
use webapi_bindings::idl::IDLOperation;
use webapi_bindings::wrapper_store::GeneratedCall;

use crate::bindings::Interface;

/// One host call of a generated fetch-area interface.
pub struct FetchCall<'a> {
    /// The receiver's wrapper id (0 for a constructor or static member).
    pub receiver: u64,
    pub interface: &'static str,
    pub operation: IDLOperation,
    pub member: &'a str,
    pub arguments: &'a [HostValue],
}

impl FetchCall<'_> {
    /// Whether the call belongs to the Window's own store: the Navigation
    /// API's owners (and the NavigateEvent constructor's Navigation), the
    /// XMLHttpRequests (over the Window's loader), the messaging objects
    /// and the dedicated Workers, created with no receiver.
    pub fn UsesWindowStore(&self) -> bool {
        self.receiver == 0
            && (crate::bindings::IsNavigation(self.interface)
                || crate::bindings::IsXMLHttpRequest(self.interface)
                || crate::messaging::IsMessaging(self.interface)
                || crate::workers::dedicated_worker::IsWorker(self.interface))
    }

    /// Whether this is FormData's constructor (its arguments convert
    /// through [`FormDataConstructorArguments`]).
    pub fn IsFormDataConstructor(&self) -> bool {
        self.interface == "FormData" && self.operation == IDLOperation::Construct
    }
}

/// Whether `interface` declares `member` (an anonymous `stringifier;` is
/// installed as toString, an iterable as `__idlIterate`).
fn Declares(interface: &str, member: &str) -> bool {
    Interface(interface).is_some_and(|entry| {
        entry.Member(member).is_some()
            || (member == "toString" && entry.stringifier)
            || (member == "__idlIterate" && entry.iterable.is_some())
    })
}

/// The generated fetch-area call `call` carries, if any. `receiver_interface`
/// answers a receiver value's local wrapper id and its fetch-area
/// interface.
pub fn ReadFetchCall<'a>(
    call: &HostCall<'a>,
    receiver_interface: &dyn Fn(&HostValue) -> Option<(u64, &'static str)>,
) -> Option<FetchCall<'a>> {
    let (receiver, interface, operation, member, arguments): (u64, &'static str, IDLOperation, &'a str, &'a [HostValue]) =
        match GeneratedCall::Read(call)? {
            GeneratedCall::Getter {
                receiver: value,
                interface,
                member,
            } => {
                let (id, actual) = receiver_interface(value)?;
                if actual != interface {
                    return None;
                }
                (id, actual, IDLOperation::Get, member, &[])
            }
            GeneratedCall::Construct { interface, arguments } => {
                let entry = Interface(interface)?;
                (0, entry.name, IDLOperation::Construct, "constructor", arguments)
            }
            GeneratedCall::Static {
                interface,
                member,
                arguments,
            } => {
                let entry = Interface(interface)?;
                (0, entry.name, IDLOperation::Call, member, arguments)
            }
            GeneratedCall::Setter {
                receiver: value,
                interface,
                member,
                value: argument,
            } => {
                let (id, actual) = receiver_interface(value)?;
                if actual != interface {
                    return None;
                }
                (id, actual, IDLOperation::Set, member, std::slice::from_ref(argument))
            }
            GeneratedCall::Operation {
                receiver: value,
                member,
                arguments,
            } if !member.starts_with("__") || member == "__idlIterate" => {
                let (id, actual) = receiver_interface(value)?;
                if !Declares(actual, member) {
                    return None;
                }
                (id, actual, IDLOperation::Call, member, arguments)
            }
            GeneratedCall::Operation { .. } => return None,
        };
    Some(FetchCall {
        receiver,
        interface,
        operation,
        member,
        arguments,
    })
}

/// The generated FormData(optional HTMLFormElement form, optional
/// HTMLElement? submitter) argument conversion (V8FormData's constructor
/// callback): `form` must be an HTMLFormElement when present and
/// `submitter` an HTMLElement or null. They cross to the host constructor
/// as node ids; `node` converts a value implementing an interface.
pub fn FormDataConstructorArguments(
    arguments: &[HostValue],
    node: &dyn Fn(&HostValue, &str) -> Option<HostValue>,
) -> Result<Vec<HostValue>, &'static str> {
    let form = match arguments.first() {
        None | Some(HostValue::Undefined(_)) => return Ok(Vec::new()),
        Some(value) => node(value, "HTMLFormElement")
            .ok_or("Failed to construct 'FormData': parameter 1 is not of type 'HTMLFormElement'.")?,
    };
    let submitter = match arguments.get(1) {
        None | Some(HostValue::Undefined(_)) | Some(HostValue::Null(_)) => HostValue::Null(JavaScriptNull),
        Some(value) => node(value, "HTMLElement")
            .ok_or("Failed to construct 'FormData': parameter 2 is not of type 'HTMLElement'.")?,
    };
    Ok(vec![form, submitter])
}
