//! The generated bootstrap's host calls that reach the realm global host
//! (moved from the facade's `window_bindings.rs`): which calls are members
//! of the [Global] Window interface (`bindings::DispatchWindow`), which are
//! members of a Window-owned platform object (Location, Navigator, Screen,
//! the plugin arrays, Crypto, PerformanceTiming: `bindings::Dispatch`), and
//! which belong to the Window's own wrapper store (its EventTarget,
//! AbortSignal and Navigation supplements) rather than the current
//! Document's bindings. Blink's V8 bindings select these by the receiver's
//! wrapper type; the realm global host's wire carries the receiver as the
//! first argument of `__domAttributeGetter` / `__domAttributeSet` /
//! `__domInvoke` (`webapi_bindings::wrapper_store::GeneratedCall`).

use javascript::javascript_runtime::{
    HostCall, HostObjectId, HostObjectRef, HostOperation, HostSymbol, HostValue,
    WeakJavaScriptHostObjectNamespace,
};
use webapi_bindings::host_result::{type_error, value};
use webapi_bindings::idl::IDLOperation;

use crate::bindings::{self as generated, WindowObjects, WindowOperation, GENERATED_RECEIVERS};
use crate::window_objects::{CRYPTO, NAVIGATOR};

/// The value a retained reference lends (another namespace's wrapper).
fn Unretained(mut value: &HostValue) -> &HostValue {
    while let HostValue::Retained(_, inner) = value {
        value = inner;
    }
    value
}

/// The member a host call on the realm global names: its own member, or
/// the operation of a `__domInvoke` whose receiver is the global.
pub fn WindowMember<'a>(call: &'a HostCall<'_>) -> Option<&'a str> {
    if call.receiver != 0 {
        return None;
    }
    if call.member != "__domInvoke" {
        return Some(call.member);
    }
    let receiver = Unretained(call.arguments.first()?);
    if !matches!(receiver, HostValue::Object(object) if object.id == 0) {
        return None;
    }
    match call.arguments.get(1)? {
        HostValue::String(member) => Some(member),
        _ => None,
    }
}

fn IsWindowSupplementMember(member: &str) -> bool {
    matches!(
        member,
        "addEventListener"
            | "removeEventListener"
            | "__eventTargetCreate"
            // A generated Window EventHandler attribute (window.idl
            // onsearch, ...): the Window's attribute event listener.
            | "__eventTargetHandlerGet"
            | "__eventTargetHandlerSet"
    ) || member.starts_with("on")
        || member.starts_with("__navigation")
        || member.starts_with("__abort")
}

/// Whether a Window-global host call runs in the Window's own bindings
/// (its supplement members; `new EventTarget()`, whose generic target
/// belongs to the Window like `__eventTargetCreate`'s; and a generated
/// brand check of a wrapper of the Window's namespace `window_namespace`).
pub fn IsWindowSupplementCall(
    call: &HostCall<'_>,
    window_namespace: &WeakJavaScriptHostObjectNamespace,
) -> bool {
    let Some(member) = WindowMember(call) else {
        return false;
    };
    let arguments = if call.member == "__domInvoke" {
        call.arguments.get(2..).unwrap_or(&[])
    } else {
        call.arguments
    };
    match member {
        // The Window's generic EventTarget and AbortController, and the
        // static operations (AbortSignal.abort / timeout / any), belong
        // to the Window's own wrapper store like its `__abort*` members;
        // a constructed NavigateEvent reads the Window's Navigation, and
        // CloseWatcher and PopStateEvent / ErrorEvent /
        // NavigationCurrentEntryChangeEvent were Window supplement members.
        "__idlConstruct" => {
            matches!(arguments.first(), Some(HostValue::String(interface)) if matches!(interface.as_str(), "EventTarget" | "AbortController" | "NavigateEvent" | "XMLHttpRequest" | "CloseWatcher" | "PopStateEvent" | "ErrorEvent" | "NavigationCurrentEntryChangeEvent" | "MessageChannel" | "MessageEvent" | "PerformanceMark" | "PerformanceObserver"))
        }
        "__idlStatic" => true,
        "__domHasInterface" => arguments
            .first()
            .and_then(webapi_bindings::native_reference::RetainedNamespace)
            .is_some_and(|namespace| namespace.Is(window_namespace)),
        member => IsWindowSupplementMember(member),
    }
}

/// The Window-owned object a generated getter, setter or operation call
/// names as its receiver.
pub fn WindowObjectReceiver(call: &HostCall<'_>) -> Option<HostObjectId> {
    if call.operation != HostOperation::kCall
        || !matches!(call.member, "__domAttributeGetter" | "__domInvoke")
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
/// generated getter (`__domAttributeGetter`), setter (`__domAttributeSet`),
/// operation and brand check (`__domHasInterface`) reach the realm global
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
    let arguments = call.arguments;
    let (receiver, operation, member, rest): (_, _, &str, &[HostValue]) = match call.member {
        "__domAttributeGetter" => match arguments {
            [receiver, HostValue::String(_), HostValue::String(member), ..] => {
                (object(Some(receiver))?, IDLOperation::Get, member, &[])
            }
            _ => return None,
        },
        "__domInvoke" => match arguments {
            [_, HostValue::String(member), candidate, HostValue::String(interface), ..]
                if member == "__domHasInterface" =>
            {
                let receiver = object(Some(candidate))?;
                return Some(WindowOperation {
                    result: value(HostValue::Boolean(generated::Implements(interface, receiver))),
                    navigation: None,
                });
            }
            [receiver, HostValue::String(member), HostValue::String(_), HostValue::String(attribute), value, ..]
                if member == "__domAttributeSet" =>
            {
                (object(Some(receiver))?, IDLOperation::Set, attribute, std::slice::from_ref(value))
            }
            [receiver, HostValue::String(member), rest @ ..] if !member.starts_with("__") => {
                (object(Some(receiver))?, IDLOperation::Call, member, rest)
            }
            _ => return None,
        },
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
/// (`__domAttributeGetter` with interface `Window`) or an operation
/// (`__domInvoke` with a Window member name), whose receiver is the global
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
    match (call.member, call.arguments) {
        ("__domAttributeGetter", [receiver, HostValue::String(interface), HostValue::String(member), ..])
            if interface == "Window" && global(receiver) =>
        {
            Some((IDLOperation::Get, member.as_str(), &[]))
        }
        ("__domInvoke", [HostValue::Object(HostObjectRef { id: 0 }), HostValue::String(member), rest @ ..])
            if !member.starts_with("__") && generated::IsWindowGlobalMember(member) =>
        {
            Some((IDLOperation::Call, member.as_str(), rest))
        }
        _ => None,
    }
}

/// NavigatorGPU's `gpu` host member (navigator_gpu.idl, a mixin of the
/// generated Navigator) on the Window-owned NAVIGATOR object.
pub fn IsNavigatorGPUGetter(call: &HostCall<'_>) -> bool {
    if call.receiver != 0 || call.operation != HostOperation::kCall || call.member != "__domAttributeGetter" {
        return false;
    }
    let [receiver, HostValue::String(interface), HostValue::String(member), ..] = call.arguments else {
        return false;
    };
    matches!(Unretained(receiver), HostValue::Object(object) if object.id == NAVIGATOR)
        && interface == "Navigator"
        && member == "gpu"
}

/// The arguments of a generated Crypto.getRandomValues call on the
/// Window-owned CRYPTO object.
pub fn CryptoGetRandomValues<'c>(call: &'c HostCall<'_>) -> Option<&'c [HostValue]> {
    if call.receiver != 0 || call.operation != HostOperation::kCall || call.member != "__domInvoke" {
        return None;
    }
    let [receiver, HostValue::String(member), rest @ ..] = call.arguments else {
        return None;
    };
    (matches!(Unretained(receiver), HostValue::Object(object) if object.id == CRYPTO)
        && member == "getRandomValues")
        .then_some(rest)
}
