//! The non-node platform objects of this area (TreeWalker, NodeIterator,
//! MutationObserver, MutationRecord, XMLSerializer, DOMParser,
//! DOMImplementation, StaticRange): their native owners live in the
//! facade's wrapper store, which this area reaches only through
//! `DOMWrapperStore` (Blink's ScriptWrappable <-> wrapper association,
//! platform/bindings/script_wrappable.h). The area never names the store's
//! type; the facade implements the trait over its native wrapper store.

use std::any::Any;
use std::rc::Rc;

use javascript::javascript_runtime::HostObjectRef;
use webapi_bindings::idl::{IDLException, IDLResult};

/// The facade's wrapper store, lent for one generated member.
pub trait DOMWrapperStore {
    /// A new wrapper of generated interface `interface` whose native owner
    /// is `object` ([NewObject] results and constructors).
    fn Wrap(&self, interface: &'static str, object: Rc<dyn Any>) -> HostObjectRef;
    /// Publish the DOM nodes kept alive by this wrapper's Member fields.
    fn TraceNodes(&self, owner: u64, nodes: &[u64]);
    /// The native owner of wrapper `id`, if it has one.
    fn Native(&self, id: u64) -> Option<Rc<dyn Any>>;
}

/// The native owner of type `T` behind wrapper `id` (the generated
/// callbacks' receiver check, Blink's V8T::ToWrappable).
pub fn NativeOf<T: 'static>(store: &dyn DOMWrapperStore, id: u64) -> IDLResult<Rc<T>> {
    store
        .Native(id)
        .and_then(|object| object.downcast::<T>().ok())
        .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
}
