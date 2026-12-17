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

/// The first host object id that names no node. A node wrapper's id is its
/// Document arena's node id (`PersistentDocument::NextNodeId`, counted up
/// from 1); the facade's other wrappers count up from 1 << 62 and the
/// Window-owned objects down from `u64::MAX`.
pub const FIRST_NON_NODE_HOST_OBJECT_ID: u64 = 1 << 61;

/// Whether `value` is a node wrapper of another Document's bindings: tagged
/// with a host-object namespace other than the one the host call entered
/// (its arguments were localized to it), whose bindings own a Document.
/// Blink has one heap, so such a Node is a valid Node argument of any
/// same-origin Document (V8Node::HasInstance checks the wrapper type only);
/// Rechrom's node ids are per Document arena, so its id must never be read
/// as a node of the receiver's Document.
pub fn NamesNodeOfAnotherDocument(value: &HostValue) -> bool {
    let Some(namespace) = RetainedNamespace(value) else {
        return false;
    };
    if namespace.IsEntered() {
        return false;
    }
    let mut inner = value;
    while let HostValue::Retained(_, next) = inner {
        inner = next;
    }
    let HostValue::Object(object) = inner else {
        return false;
    };
    if object.id == 0 || object.id >= FIRST_NON_NODE_HOST_OBJECT_ID {
        return false;
    }
    // A destroyed namespace's wrapper (a detached frame's) names no node of
    // this Document either.
    namespace
        .Upgrade()
        .is_none_or(|namespace| namespace.NativeDocumentOwner().is_some())
}

/// The native owner of type `T` behind a retained host value.
pub fn RetainedNativeOwner<T: Any>(value: &HostValue) -> Option<Rc<T>> {
    RetainedNativeReference(value)?.NativeOwner::<T>()
}
