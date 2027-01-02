//! The generated bootstrap's host calls that reach the realm global host
//! (moved from the facade's `window_bindings.rs`): which calls are members
//! of the [Global] Window interface (`bindings::DispatchWindow`), which are
//! members of a Window-owned platform object (Location, Navigator, Screen,
//! the plugin arrays, Crypto, PerformanceTiming: `bindings::Dispatch`), and
//! which belong to the Window's own wrapper store (its EventTarget,
//! AbortSignal and Navigation supplements) rather than the current
//! Document's bindings. Blink's V8 bindings select these by the receiver's
//! wrapper type; the realm global host's wire carries the receiver as the
//! first argument of a native getter (`__domAttributeGetter`) and of a
//! generated member function's typed call (`webapi_bindings::
//! binding_member`, read by `webapi_bindings::wrapper_store::GeneratedCall`).

use javascript::javascript_runtime::{
    HostBindingKind, HostCall, HostObjectId, HostObjectRef, HostOperation, HostSymbol, HostValue,
    WeakJavaScriptHostObjectNamespace,
};
use webapi_bindings::binding_member::BindingMemberRef;
use webapi_bindings::host_result::{type_error, value};
use webapi_bindings::idl::IDLOperation;
use webapi_bindings::wrapper_store::GeneratedCall;

use crate::bindings::{self as generated, WindowObjects, WindowOperation, GENERATED_RECEIVERS};
use crate::window_objects::{CLIPBOARD, CRYPTO, NAVIGATOR, NAVIGATOR_UA_DATA, SCREEN};
use crate::window_supplements::WindowSupplement;

/// The value a retained reference lends (another namespace's wrapper).
fn Unretained(mut value: &HostValue) -> &HostValue {
    while let HostValue::Retained(_, inner) = value {
        value = inner;
    }
    value
}

/// The member a host call on the realm global names: its own member, or
/// the host member of a generated member function's call whose receiver
/// is the global (`BindingMemberRef::HostMember`: an operation's name, the
/// setter / constructor / static / EventHandler algorithm's entry).
pub fn WindowMember<'a>(call: &'a HostCall<'_>) -> Option<&'a str> {
    if call.receiver != 0 {
        return None;
    }
    let Some(binding) = BindingMemberRef::Of(call) else {
        return Some(call.member);
    };
    let receiver = Unretained(call.arguments.first()?);
    if !matches!(receiver, HostValue::Object(object) if object.id == 0) {
        return None;
    }
    Some(binding.HostMember())
}

fn IsWindowSupplementMember(member: &str) -> bool {
    matches!(
        member,
        "addEventListener"
            | "removeEventListener"
            | "__eventTargetCreate"
            // GlobalFetch::ScopedFetcher::From (global_fetch.cc:54-76).
            // The loader and pending fetches belong to the execution
            // context, even after the initial empty Document is replaced.
            | "__fetchStart"
            // A generated Window EventHandler attribute (window.idl
            // onsearch, ...): the Window's attribute event listener.
            | "__eventTargetHandlerGet"
            | "__eventTargetHandlerSet"
    ) || member.starts_with("on")
        || member.starts_with("__navigation")
        || member.starts_with("__abort")
}

/// The declaring interface of a generated operation whose receiver
/// still needs to be resolved by the Window Agent. Ordinary wrappers
/// already carry their owner and object id.
pub fn WindowProxyOperationInterface(call: &HostCall<'_>) -> Option<&'static str> {
    if !matches!(call.arguments.first(), Some(HostValue::JavaScriptValue(_)))
        || call.binding?.kind != HostBindingKind::Operation
    {
        return None;
    }
    Some(BindingMemberRef::Of(call)?.interface.name)
}

// The Screen singleton's inherited operations take listeners and
// Event wrappers from the Window store (screen.h:48-52). Keep those
// arguments in that namespace, as for the other native EventTargets.
fn IsScreenEventTargetCall(call: &HostCall<'_>) -> bool {
    call.receiver == 0
        && call.binding.is_some()
        && matches!(call.arguments.first().map(Unretained),
            Some(HostValue::Object(object)) if object.id == SCREEN)
        && BindingMemberRef::Of(call).is_some_and(|binding| binding.interface.name == "EventTarget")
}

/// Whether a Window-global host call runs in the Window's own bindings
/// (its supplement members; `new EventTarget()`, whose generic target
/// belongs to the Window like `__eventTargetCreate`'s; and a generated
/// brand check of a wrapper of the Window's namespace `window_namespace`).
pub fn IsWindowSupplementCall(
    call: &HostCall<'_>,
    window_namespace: &WeakJavaScriptHostObjectNamespace,
    constructors: &[&str],
) -> bool {
    if IsScreenEventTargetCall(call) {
        return true;
    }
    let Some(member) = WindowMember(call) else {
        return false;
    };
    match member {
        // The Window's generic EventTarget and AbortController, and the
        // static operations (AbortSignal.abort / timeout / any), belong
        // to the Window's own wrapper store like its `__abort*` members;
        // a constructed NavigateEvent reads the Window's Navigation, and
        // CloseWatcher and PopStateEvent / ErrorEvent /
        // NavigationCurrentEntryChangeEvent were Window supplement members.
        "__idlConstruct" => {
            matches!(GeneratedCall::Read(call), Some(GeneratedCall::Construct { interface, .. }) if constructors.contains(&interface) || matches!(interface, "EventTarget" | "AbortController" | "NavigateEvent" | "XMLHttpRequest" | "CloseWatcher" | "PopStateEvent" | "ErrorEvent" | "PromiseRejectionEvent" | "NavigationCurrentEntryChangeEvent" | "MessageChannel" | "MessageEvent" | "FileReader" | "BroadcastChannel" | "WebSocket" | "EventSource" | "TaskController" | "TaskPriorityChangeEvent"))
        }
        "__idlStatic" => true,
        // DOMWrapperWorld::DOMDataStore (dom_wrapper_world.cc) resolves
        // the receiver in its own world. Before Localize we have the
        // retained owner. Afterwards a bare id is local to the entered
        // host call, even if the Window has installed a new Document.
        "__domHasInterface" => match call.arguments.first() {
            Some(HostValue::Object(_)) => window_namespace.IsEntered(),
            Some(value) => webapi_bindings::native_reference::RetainedNamespace(value)
                .is_some_and(|namespace| namespace.Is(window_namespace)),
            None => false,
        },
        member => IsWindowSupplementMember(member),
    }
}

/// The Window-owned object a generated getter, setter or operation call
/// names as its receiver.
pub fn WindowObjectReceiver(call: &HostCall<'_>) -> Option<HostObjectId> {
    if call.operation != HostOperation::kCall
        || IsScreenEventTargetCall(call)
        || !(call.member == "__domAttributeGetter" || call.binding.is_some())
    {
        return None;
    }
    match Unretained(call.arguments.first()?) {
        HostValue::Object(object) if GENERATED_RECEIVERS.contains(&object.id) => Some(object.id),
        _ => None,
    }
}

/// A generated member call on a Window-owned platform object (Location,
/// Navigator, Screen, the plugin arrays: `bindings::Dispatch`): the
/// generated getter (`__domAttributeGetter`), setter and operation member
/// functions and brand check (`__domHasInterface`) reach the realm global
/// host with the object as their receiver argument. `None` for any other
/// call.
pub fn DispatchWindowObject(objects: &WindowObjects<'_>, call: &HostCall<'_>) -> Option<WindowOperation> {
    if call.receiver != 0 || call.operation != HostOperation::kCall || call.symbol != HostSymbol::kNone {
        return None;
    }
    fn object(value: Option<&HostValue>) -> Option<HostObjectId> {
        match Unretained(value?) {
            HostValue::Object(object) if GENERATED_RECEIVERS.contains(&object.id) => Some(object.id),
            _ => None,
        }
    }
    // Screen inherits EventTarget (screen.idl). Let the events area
    // validate its stored native target and dispatch inherited members.
    if IsScreenEventTargetCall(call) {
        return None;
    }
    if call.binding.is_none() && call.member == "__domHasInterface" {
        let [candidate, HostValue::String(interface), ..] = call.arguments else {
            return None;
        };
        let receiver = object(Some(candidate))?;
        if receiver == SCREEN && interface == "EventTarget" {
            return None;
        }
        return Some(WindowOperation {
            result: value(HostValue::Boolean(generated::Implements(interface, receiver))),
            navigation: None,
        });
    }
    let (receiver, operation, member, rest): (_, _, &str, &[HostValue]) = match GeneratedCall::Read(call)? {
        GeneratedCall::Getter { receiver, member, .. } => {
            (object(Some(receiver))?, IDLOperation::Get, member, &[])
        }
        GeneratedCall::Setter {
            receiver,
            member,
            value,
            ..
        } => (object(Some(receiver))?, IDLOperation::Set, member, std::slice::from_ref(value)),
        GeneratedCall::Operation {
            receiver,
            member,
            arguments,
        } if !member.starts_with("__") => (object(Some(receiver))?, IDLOperation::Call, member, arguments),
        _ => return None,
    };
    Some(
        generated::Dispatch(objects, receiver, operation, member, rest).unwrap_or_else(|| {
            WindowOperation {
                result: type_error("Illegal invocation"),
                navigation: None,
            }
        }),
    )
}

/// A generated member call of the realm global's Window interface
/// (window.idl is [Global]; `bindings::DispatchWindow`): a native getter
/// (`__domAttributeGetter` with interface `Window`) or an operation's
/// member function of a Window member, whose receiver is the global
/// object (or undefined / null, which select it).
pub fn WindowGlobalCall<'c>(call: &'c HostCall<'_>) -> Option<(IDLOperation, &'c str, &'c [HostValue])> {
    if call.receiver != 0 || call.operation != HostOperation::kCall || call.symbol != HostSymbol::kNone {
        return None;
    }
    let global = |value: &HostValue| {
        matches!(
            value,
            HostValue::Object(HostObjectRef { id: 0 }) | HostValue::Undefined(_) | HostValue::Null(_)
        )
    };
    match GeneratedCall::Read(call)? {
        GeneratedCall::Getter {
            receiver,
            interface,
            member,
        } if interface == "Window" && global(receiver) => Some((IDLOperation::Get, member, &[])),
        GeneratedCall::Operation {
            receiver: HostValue::Object(HostObjectRef { id: 0 }),
            member,
            arguments,
        } if !member.starts_with("__") && generated::IsWindowGlobalMember(member) => {
            Some((IDLOperation::Call, member, arguments))
        }
        _ => None,
    }
}

/// The Window supplement a generated getter reads (`window_supplements`):
/// Navigator's connection / userActivation and Screen's orientation (host
/// members of the generated Navigator and Screen, on the Window-owned
/// NAVIGATOR / SCREEN objects) and the Window's visualViewport (a host
/// member of the generated Window, on the global).
pub fn SupplementGetter(call: &HostCall<'_>) -> Option<WindowSupplement> {
    if call.receiver != 0 || call.operation != HostOperation::kCall || call.member != "__domAttributeGetter" {
        return None;
    }
    let [receiver, HostValue::String(interface), HostValue::String(member), ..] = call.arguments else {
        return None;
    };
    let receiver = match Unretained(receiver) {
        HostValue::Object(object) => object.id,
        HostValue::Undefined(_) | HostValue::Null(_) => 0,
        _ => return None,
    };
    Some(match (receiver, interface.as_str(), member.as_str()) {
        (NAVIGATOR, "Navigator", "connection") => WindowSupplement::NetworkInformation,
        (NAVIGATOR, "Navigator", "userActivation") => WindowSupplement::UserActivation,
        (SCREEN, "Screen", "orientation") => WindowSupplement::ScreenOrientation,
        (0, "Window", "visualViewport") => WindowSupplement::VisualViewport,
        _ => return None,
    })
}

/// The fetch area's Window store objects a generated getter reads, by
/// interface: Window.scheduler (WindowOrWorkerScheduler::scheduler, the
/// DOMScheduler supplement), Navigator.locks (NavigatorLocks::locks, the
/// LockManager), Navigator.permissions (NavigatorPermissions::permissions)
/// and Navigator.storage (NavigatorStorageQuota::storage, the
/// StorageManager): host members of the generated Window and Navigator.
pub fn ScriptSupplementGetter(call: &HostCall<'_>) -> Option<&'static str> {
    if call.receiver != 0 || call.operation != HostOperation::kCall || call.member != "__domAttributeGetter" {
        return None;
    }
    let [receiver, HostValue::String(interface), HostValue::String(member), ..] = call.arguments else {
        return None;
    };
    let receiver = match Unretained(receiver) {
        HostValue::Object(object) => object.id,
        HostValue::Undefined(_) | HostValue::Null(_) => 0,
        _ => return None,
    };
    Some(match (receiver, interface.as_str(), member.as_str()) {
        (0, "Window", "scheduler") => "Scheduler",
        (NAVIGATOR, "Navigator", "locks") => "LockManager",
        (NAVIGATOR, "Navigator", "permissions") => "Permissions",
        (NAVIGATOR, "Navigator", "storage") => "StorageManager",
        _ => return None,
    })
}

/// The arguments of a generated Navigator.sendBeacon call
/// (navigator_beacon.idl, a host member of the generated Navigator) on the
/// Window-owned NAVIGATOR object; the facade runs it over the Window's
/// loader (webapi_fetch's NavigatorBeacon).
pub fn NavigatorSendBeacon<'c>(call: &'c HostCall<'_>) -> Option<&'c [HostValue]> {
    if call.receiver != 0 || call.operation != HostOperation::kCall {
        return None;
    }
    match GeneratedCall::Read(call)? {
        GeneratedCall::Operation {
            receiver,
            member,
            arguments,
        } if member == "sendBeacon"
            && matches!(Unretained(receiver), HostValue::Object(object) if object.id == NAVIGATOR) =>
        {
            Some(arguments)
        }
        _ => None,
    }
}

/// A generated Clipboard.read / readText / write / writeText call
/// (clipboard.idl, host members of the generated Clipboard) on the
/// Window-owned CLIPBOARD object: the member and its arguments (read's
/// overload index first; write's ClipboardItem elements). The facade runs
/// it over the frame's SystemClipboard (ClipboardPromise).
pub fn ClipboardCall<'c>(call: &'c HostCall<'_>) -> Option<(&'c str, &'c [HostValue])> {
    if call.receiver != 0 || call.operation != HostOperation::kCall {
        return None;
    }
    match GeneratedCall::Read(call)? {
        GeneratedCall::Operation {
            receiver,
            member,
            arguments,
        } if matches!(member, "read" | "readText" | "write" | "writeText")
            && matches!(Unretained(receiver), HostValue::Object(object) if object.id == CLIPBOARD) =>
        {
            Some((member, arguments))
        }
        _ => None,
    }
}

/// The arguments of a generated NavigatorUAData.getHighEntropyValues call
/// ([CallWith=ScriptState]) on the Window-owned NAVIGATOR_UA_DATA object.
pub fn NavigatorUADataGetHighEntropyValues<'c>(call: &'c HostCall<'_>) -> Option<&'c [HostValue]> {
    if call.receiver != 0 || call.operation != HostOperation::kCall {
        return None;
    }
    match GeneratedCall::Read(call)? {
        GeneratedCall::Operation {
            receiver,
            member,
            arguments,
        } if member == "getHighEntropyValues"
            && matches!(Unretained(receiver), HostValue::Object(object) if object.id == NAVIGATOR_UA_DATA) =>
        {
            Some(arguments)
        }
        _ => None,
    }
}

/// The arguments of a generated Crypto.getRandomValues call on the
/// Window-owned CRYPTO object.
pub fn CryptoGetRandomValues<'c>(call: &'c HostCall<'_>) -> Option<&'c [HostValue]> {
    match GeneratedCall::Read(call)? {
        GeneratedCall::Operation {
            receiver,
            member,
            arguments,
        } if member == "getRandomValues"
            && matches!(Unretained(receiver), HostValue::Object(object) if object.id == CRYPTO) =>
        {
            Some(arguments)
        }
        _ => None,
    }
}
