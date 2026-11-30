//! The generated interfaces of this area (`idl`): their registration
//! entries, the receiver check (Blink's WrapperTypeInfo check of the
//! generated callbacks) and the selection of each interface's native
//! implementation.
//!
//! Every receiver is a native object of the Window's wrapper store
//! (`wrapper_store::FetchBindingsHost`); its `ScriptInterfaceName` is its
//! most derived interface. The facade recognises a generated member call
//! on such a wrapper (and the generated constructors and static
//! operations) and calls `DispatchAbort` or `DispatchTrustedTypes` from
//! its prepared continuation, which lends the current script invocation:
//! AbortSignal's algorithms dispatch `abort` events and Trusted Types
//! policies call their author callbacks.

use interaction::default::core::dom::abort_signal::AbortSignalInvocation;
use javascript::javascript_runtime::{
    HostObjectId, HostResult, HostValue, JavaScriptHostRuntime,
};
use webapi_bindings::idl::{IDLInterfaceEntry, IDLOperation};

use crate::abort_signal::AbortBinding;
use crate::trusted_types::{TrustedTypesBinding, TrustedTypesState};
use crate::wrapper_store::FetchBindingsHost;

pub use crate::idl::{BOOTSTRAP_SOURCE, INTERFACES};

/// The registration entry of this area's interface `name`.
pub fn Interface(name: &str) -> Option<&'static IDLInterfaceEntry> {
    INTERFACES.iter().copied().find(|entry| entry.name == name)
}

/// Whether `interface` is one of the Trusted Types interfaces (their
/// natives need the script runtime: policies run author callbacks).
pub fn IsTrustedTypes(interface: &str) -> bool {
    interface.starts_with("Trusted")
}

/// The generated interface of wrapper `receiver`: its native object's
/// interface, when this area binds it.
pub fn ReceiverInterface(store: &dyn FetchBindingsHost, receiver: HostObjectId) -> Option<&'static str> {
    let native = store.ScriptObject(receiver)?;
    Interface(native.ScriptInterfaceName()).map(|entry| entry.name)
}

/// Whether wrapper `receiver` implements this area's interface
/// `interface` (no interface of this area derives from another).
pub fn Implements(store: &dyn FetchBindingsHost, interface: &str, receiver: HostObjectId) -> bool {
    ReceiverInterface(store, receiver) == Some(interface)
}

/// Dispatch `member` of AbortController / AbortSignal on wrapper
/// `receiver` (0 for the constructor and the static operations). `None`
/// when the interface binds no such member for `operation`.
pub fn DispatchAbort(
    store: &dyn FetchBindingsHost,
    invoker: &dyn AbortSignalInvocation,
    interface: &str,
    receiver: HostObjectId,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    use crate::idl;
    let mut binding = AbortBinding {
        store,
        invoker,
        receiver,
    };
    match interface {
        "AbortController" => idl::DispatchAbortController(&mut binding, operation, member, arguments),
        "AbortSignal" => idl::DispatchAbortSignal(&mut binding, operation, member, arguments),
        _ => None,
    }
}

/// Dispatch `member` of Headers on wrapper `receiver` (0 for the
/// constructor). Headers calls no script, so it needs no invocation.
pub fn DispatchHeaders(
    store: &dyn FetchBindingsHost,
    receiver: HostObjectId,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let mut binding = crate::headers::HeadersBinding { store, receiver };
    crate::idl::DispatchHeaders(&mut binding, operation, member, arguments)
}

/// Dispatch `member` of a Trusted Types interface on wrapper `receiver`.
#[allow(clippy::too_many_arguments)]
pub fn DispatchTrustedTypes(
    state: &TrustedTypesState,
    store: &dyn FetchBindingsHost,
    runtime: &mut dyn JavaScriptHostRuntime,
    interface: &str,
    receiver: HostObjectId,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    use crate::idl;
    let mut binding = TrustedTypesBinding {
        state,
        store,
        runtime,
        receiver,
    };
    match interface {
        "TrustedHTML" => idl::DispatchTrustedHTML(&mut binding, operation, member, arguments),
        "TrustedScript" => idl::DispatchTrustedScript(&mut binding, operation, member, arguments),
        "TrustedScriptURL" => {
            idl::DispatchTrustedScriptURL(&mut binding, operation, member, arguments)
        }
        "TrustedTypePolicy" => {
            idl::DispatchTrustedTypePolicy(&mut binding, operation, member, arguments)
        }
        "TrustedTypePolicyFactory" => {
            idl::DispatchTrustedTypePolicyFactory(&mut binding, operation, member, arguments)
        }
        _ => None,
    }
}
