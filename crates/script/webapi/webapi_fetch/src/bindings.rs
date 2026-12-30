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

use interaction::abort::AbortSignalInvocation;
use javascript::javascript_runtime::{
    HostObjectId, HostResult, HostValue, JavaScriptHostRuntime,
};
use webapi_bindings::idl::{IDLInterfaceEntry, IDLOperation};

use crate::abort_signal::AbortBinding;
use crate::doors::{XMLHttpRequestEventDispatcher, XMLHttpRequestLoaderHost};
use crate::navigation::{NavigationBinding, NavigationState};
use crate::trusted_types::{TrustedTypesBinding, TrustedTypesState};
use crate::wrapper_store::FetchBindingsHost;
use crate::xml_http_request::XMLHttpRequestBinding;
use interaction::script::ScriptInvocation;

pub use crate::idl::{BOOTSTRAP_SOURCE, INTERFACES};

/// The registration entry of this area's interface `name`.
pub fn Interface(name: &str) -> Option<&'static IDLInterfaceEntry> {
    if crate::url_pattern::AVAILABLE && name == "URLPattern" {
        return crate::idl::URL_PATTERN_INTERFACES.first().copied();
    }
    let entries = if crate::streams::IsStreamPipe(name) {
        crate::idl::STREAM_PIPES_INTERFACES
    } else {
        INTERFACES
    };
    entries.iter().copied().find(|entry| entry.name == name)
}

/// Whether `interface` is one of the Trusted Types interfaces (their
/// natives need the script runtime: policies run author callbacks).
pub fn IsTrustedTypes(interface: &str) -> bool {
    interface.starts_with("Trusted")
}

/// The generated interface of wrapper `receiver`: its native object's
/// interface, when this area binds it.
pub fn ReceiverInterface(store: &dyn FetchBindingsHost, receiver: HostObjectId) -> Option<&'static str> {
    if let Some(native) = store.ScriptObject(receiver) {
        if let Some(entry) = Interface(native.ScriptInterfaceName()) {
            return Some(entry.name);
        }
    }
    // PopStateEvent, ErrorEvent and NavigationCurrentEntryChangeEvent are
    // Event wrappers (trusted ones carry no store object): the translated
    // Event's InterfaceName.
    let event = store.BoundEvent(receiver)?;
    let event = event.borrow();
    let name = event.InterfaceName();
    // A trusted MessageEvent (MessagePort's accept task) and FormDataEvent
    // (form submission's formdata event) likewise.
    // A TaskPriorityChangeEvent (TaskSignal's prioritychange, or a
    // script-constructed one) likewise.
    if !IsNavigationEvent(&name)
        && name != "MessageEvent"
        && name != "FormDataEvent"
        && name != "TaskPriorityChangeEvent"
    {
        return None;
    }
    Interface(&name).map(|entry| entry.name)
}

/// Whether wrapper `receiver` implements this area's interface
/// `interface`: its native object's interface or one it inherits within
/// this area (XMLHttpRequest and XMLHttpRequestUpload derive
/// XMLHttpRequestEventTarget; the EventTarget and Event parents belong to
/// the events area).
pub fn Implements(store: &dyn FetchBindingsHost, interface: &str, receiver: HostObjectId) -> bool {
    let mut current = ReceiverInterface(store, receiver);
    while let Some(name) = current {
        if name == interface {
            return true;
        }
        current = Interface(name)
            .and_then(|entry| entry.inherits)
            .and_then(|parent| Interface(parent).map(|entry| entry.name));
    }
    false
}

/// The Navigation API interfaces (`navigation::NavigationBinding`).
pub fn IsNavigation(interface: &str) -> bool {
    matches!(
        interface,
        "Navigation"
            | "NavigationHistoryEntry"
            | "NavigationDestination"
            | "NavigationTransition"
            | "NavigationActivation"
            | "NavigationPrecommitController"
            | "NavigationDeferPageSwapController"
            | "NavigateEvent"
    )
}

pub use crate::navigation::{IsNavigationEvent, NavigationEventImplements};

/// Dispatch `member` of PopStateEvent, ErrorEvent or
/// NavigationCurrentEntryChangeEvent on Event wrapper `receiver` (0 for a
/// constructor) in the Window's navigation script invocation; `history`
/// is the Window's History (PopStateEvent.state). The receiver check is
/// [`NavigationEventImplements`]; the inherited Event members stay the
/// events area's. `None` when the interface binds no such member.
#[allow(clippy::too_many_arguments)]
pub fn DispatchNavigationEvent(
    state: &NavigationState,
    store: &dyn FetchBindingsHost,
    invocation: &dyn ScriptInvocation,
    history: Option<&std::rc::Rc<interaction::navigation::History>>,
    interface: &str,
    receiver: HostObjectId,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    use crate::idl;
    let mut binding = crate::navigation::NavigationEventBinding {
        state,
        store,
        invocation,
        history,
        receiver,
    };
    match interface {
        "PopStateEvent" => idl::DispatchPopStateEvent(&mut binding, operation, member, arguments),
        "ErrorEvent" => idl::DispatchErrorEvent(&mut binding, operation, member, arguments),
        "PromiseRejectionEvent" => {
            idl::DispatchPromiseRejectionEvent(&mut binding, operation, member, arguments)
        }
        "NavigationCurrentEntryChangeEvent" => idl::DispatchNavigationCurrentEntryChangeEvent(
            &mut binding,
            operation,
            member,
            arguments,
        ),
        _ => None,
    }
}

/// The XMLHttpRequest interfaces (`xml_http_request::XMLHttpRequestBinding`;
/// XMLHttpRequestEventTarget and XMLHttpRequestUpload bind no native
/// member).
pub fn IsXMLHttpRequest(interface: &str) -> bool {
    matches!(
        interface,
        "XMLHttpRequest" | "XMLHttpRequestEventTarget" | "XMLHttpRequestUpload"
    )
}

/// Dispatch `member` of a Navigation API interface on wrapper `receiver`
/// in the current script invocation `invocation`. A host member
/// (NavigateEvent's constructor, formData, sourceElement) is answered by
/// `NavigationState::InvokeHost`. `None` when the interface binds no such
/// member for `operation`.
#[allow(clippy::too_many_arguments)]
pub fn DispatchNavigation(
    state: &NavigationState,
    store: &dyn FetchBindingsHost,
    invocation: &dyn ScriptInvocation,
    interface: &str,
    receiver: HostObjectId,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    use crate::idl;
    let host_member = match operation {
        IDLOperation::Construct => Some("constructor"),
        IDLOperation::Get if matches!(member, "formData" | "sourceElement") => Some(member),
        _ => None,
    };
    if let Some(host_member) = host_member {
        return state.InvokeHost(store, invocation, interface, receiver, host_member, arguments);
    }
    let mut binding = NavigationBinding {
        state,
        store,
        invocation,
        receiver,
    };
    let result = match interface {
        "Navigation" => idl::DispatchNavigation(&mut binding, operation, member, arguments),
        "NavigationHistoryEntry" => {
            idl::DispatchNavigationHistoryEntry(&mut binding, operation, member, arguments)
        }
        "NavigationDestination" => {
            idl::DispatchNavigationDestination(&mut binding, operation, member, arguments)
        }
        "NavigationTransition" => {
            idl::DispatchNavigationTransition(&mut binding, operation, member, arguments)
        }
        "NavigationActivation" => {
            idl::DispatchNavigationActivation(&mut binding, operation, member, arguments)
        }
        "NavigationPrecommitController" => {
            idl::DispatchNavigationPrecommitController(&mut binding, operation, member, arguments)
        }
        "NavigateEvent" => idl::DispatchNavigateEvent(&mut binding, operation, member, arguments),
        "NavigationDeferPageSwapController" => {
            idl::DispatchNavigationDeferPageSwapController(&mut binding, operation, member, arguments)
        }
        _ => None,
    };
    // The projection traces the receiver after every member (its retained
    // script values: state, info, handlers).
    if let Some(object) = store.ScriptObject(receiver) {
        store.Trace(object);
    }
    result
}

/// Dispatch `member` of XMLHttpRequest on wrapper `receiver` (0 for the
/// constructor). Listeners run inside open(), send() and abort() through
/// `events`; the caller holds no borrow its listeners could reenter.
/// `response` is a host member: the facade answers it from
/// `XMLHttpRequest::ResponseValue`. `None` when XMLHttpRequest binds no
/// such member for `operation`.
#[allow(clippy::too_many_arguments)]
pub fn DispatchXMLHttpRequest(
    store: &dyn FetchBindingsHost,
    loader: &dyn XMLHttpRequestLoaderHost,
    events: &dyn XMLHttpRequestEventDispatcher,
    document_url: &str,
    random_bytes: &dyn Fn(&mut [u8]),
    interface: &str,
    receiver: HostObjectId,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    use crate::idl;
    let mut binding = XMLHttpRequestBinding {
        store,
        loader,
        events,
        document_url,
        random_bytes,
        receiver,
    };
    match interface {
        "XMLHttpRequest" => idl::DispatchXMLHttpRequest(&mut binding, operation, member, arguments),
        _ => None,
    }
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
