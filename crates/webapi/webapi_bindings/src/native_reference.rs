//! Native-object references crossing a host-object namespace boundary
//! (Blink ToScriptWrappable / V8 wrapper identity,
//! bindings/core/v8/v8_binding_for_core.h). A `HostValue::Retained` carries
//! the original binding cell and native owner as a
//! `JavaScriptNativeObjectReference`; these readers unwrap it.

use javascript::javascript_runtime::{HostValue, JavaScriptNativeObjectReference};
use std::any::Any;
use std::rc::Rc;

/// The cross-namespace reference a retained host value carries, if any.
pub fn RetainedNativeReference(value: &HostValue) -> Option<&JavaScriptNativeObjectReference> {
    let HostValue::Retained(owner, _) = value else {
        return None;
    };
    owner.downcast_ref::<JavaScriptNativeObjectReference>()
}

/// The native owner of type `T` behind a retained host value.
pub fn RetainedNativeOwner<T: Any>(value: &HostValue) -> Option<Rc<T>> {
    RetainedNativeReference(value)?.NativeOwner::<T>()
}
