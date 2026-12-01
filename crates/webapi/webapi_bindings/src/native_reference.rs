//! Native-object references crossing a host-object namespace boundary
//! (Blink ToScriptWrappable / V8 wrapper identity,
//! bindings/core/v8/v8_binding_for_core.h). A `HostValue::Retained` carries
//! the original binding cell and native owner as a
//! `JavaScriptNativeObjectReference`; these readers unwrap it.

use javascript::javascript_runtime::{
    HostValue, JavaScriptNativeObjectReference, WeakJavaScriptHostObjectNamespace,
};
use std::any::Any;
use std::rc::Rc;

/// The cross-namespace reference a retained host value carries, if any.
pub fn RetainedNativeReference(value: &HostValue) -> Option<&JavaScriptNativeObjectReference> {
    let HostValue::Retained(owner, _) = value else {
        return None;
    };
    owner.downcast_ref::<JavaScriptNativeObjectReference>()
}

/// The host-object namespace a retained wrapper value belongs to (a lent
/// native reference's, or the namespace that wrapped it).
pub fn RetainedNamespace(value: &HostValue) -> Option<WeakJavaScriptHostObjectNamespace> {
    let HostValue::Retained(owner, _) = value else {
        return None;
    };
    if let Some(reference) = owner.downcast_ref::<JavaScriptNativeObjectReference>() {
        return Some(reference.Namespace().clone());
    }
    owner.downcast_ref::<WeakJavaScriptHostObjectNamespace>().cloned()
}

/// The local wrapper id of an interface-typed argument: a wrapper of the
/// host-object namespace `local` (the realm's), as it crossed or still lent
/// with its native owner.
pub fn LocalHostObject(
    value: &HostValue,
    local: &dyn Fn() -> Option<WeakJavaScriptHostObjectNamespace>,
) -> Option<u64> {
    match value {
        HostValue::Object(object) => Some(object.id),
        HostValue::Retained(_, inner) => {
            let namespace = RetainedNamespace(value)?;
            if namespace.Is(&local()?) {
                LocalHostObject(inner, local)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// The native owner of type `T` behind a retained host value.
pub fn RetainedNativeOwner<T: Any>(value: &HostValue) -> Option<Rc<T>> {
    RetainedNativeReference(value)?.NativeOwner::<T>()
}
