//! The Window's native wrapper store as the fetch area sees it.
//!
//! The facade owns one store per Window execution context (Blink's
//! DOMDataStore plus the ScriptWrappable trace graph and the
//! ExecutionContext): wrapper identities, trace publication, bound native
//! events and the AbortSignal context. Other areas wrap their own natives
//! in the same store, so it stays in the facade and is lent here as
//! [`FetchBindingsHost`]. Each trait has one focus.

use dom::DOM;
use interaction::abort::{AbortSignal, AbortSignalContext};
use interaction::script::ScriptNativeObject;
use interaction::events::{EventClock, EventRef, EventTarget};
use javascript::javascript_runtime::{HostObjectTraceChange, HostValue};
use std::{any::Any, cell::RefCell, rc::Rc};
use webapi_bindings::wrapper_store::NativeObjectStore;

/// Wrapper identity and tracing (DOMDataStore, ScriptWrappable::Trace).
pub trait NativeWrapperStore {
    /// A fresh host object id.
    fn Allocate(&self) -> u64;
    /// Bind `object` to the wrapper `id`.
    fn StoreAt(&self, id: u64, object: Rc<dyn ScriptNativeObject>);
    /// The wrapper id of `object`, binding a new one if it has none.
    fn EnsureObject(&self, object: Rc<dyn ScriptNativeObject>) -> u64;
    /// Publish `object`'s trace edges (and its native children's).
    fn Trace(&self, object: Rc<dyn ScriptNativeObject>);
    /// Publish one trace-graph change.
    fn PublishChange(&self, change: HostObjectTraceChange);
    /// The script value of the wrapper `id` in the Window's namespace.
    fn NativeValue(&self, id: u64) -> HostValue;
    /// The native object bound to the wrapper `id`.
    fn ScriptObject(&self, id: u64) -> Option<Rc<dyn ScriptNativeObject>>;
    /// The wrapper id bound to a native object identity, if any.
    fn WrapperId(&self, identity: usize) -> Option<u64>;
}

// Every Window store (`webapi_bindings::wrapper_store`) is the fetch area's
// wrapper store.
impl<T: NativeObjectStore<Native = dyn ScriptNativeObject>> NativeWrapperStore for T {
    fn Allocate(&self) -> u64 {
        NativeObjectStore::Allocate(self)
    }
    fn StoreAt(&self, id: u64, object: Rc<dyn ScriptNativeObject>) {
        NativeObjectStore::StoreAt(self, id, object)
    }
    fn EnsureObject(&self, object: Rc<dyn ScriptNativeObject>) -> u64 {
        NativeObjectStore::EnsureObject(self, object)
    }
    fn Trace(&self, object: Rc<dyn ScriptNativeObject>) {
        NativeObjectStore::Trace(self, object)
    }
    fn PublishChange(&self, change: HostObjectTraceChange) {
        NativeObjectStore::Publish(self, vec![change])
    }
    fn NativeValue(&self, id: u64) -> HostValue {
        NativeObjectStore::NativeValue(self, id)
    }
    fn ScriptObject(&self, id: u64) -> Option<Rc<dyn ScriptNativeObject>> {
        NativeObjectStore::ScriptObject(self, id)
    }
    fn WrapperId(&self, identity: usize) -> Option<u64> {
        NativeObjectStore::WrapperId(self, identity)
    }
}

/// Native events and event targets bound to wrappers.
pub trait NativeEventWrappers {
    /// Bind a script-constructed native event to a new wrapper.
    fn BindConstructedEvent(&self, event: &EventRef) -> u64;
    /// The native event bound to the wrapper `id`.
    fn BoundEvent(&self, id: u64) -> Option<EventRef>;
    /// The wrapper id of the first native EventTarget `matches` selects.
    fn FindEventTarget(&self, matches: &mut dyn FnMut(&Rc<EventTarget>) -> bool) -> Option<u64>;
    /// A new EventTarget for the native object bound at the allocated
    /// wrapper `id` (its listener records live in the facade's host graph,
    /// as `new EventTarget()`'s generic target does): XMLHttpRequest and
    /// XMLHttpRequestUpload. `None` until the facade provides it.
    fn CreateEventTarget(&self, _id: u64) -> Option<Rc<EventTarget>> {
        None
    }
}

/// The Window ExecutionContext facts the fetch area reads.
pub trait FetchExecutionContext {
    fn Preferences(&self) -> webapi_bindings::ExecutionContextPreferences;
    /// ExecutionContext::IsContextDestroyed.
    fn IsContextDestroyed(&self) -> bool;
    /// The Window's current Document.
    fn Document(&self) -> Option<Rc<RefCell<DOM>>>;
    fn FetchSettings(&self) -> Option<loader::fetch::FetchClientSettings>;
    /// The embedding's event clock, once bound.
    fn Clock(&self) -> Option<Rc<dyn EventClock>>;
    /// The AbortSignal context of a signal bound to the wrapper `id`.
    fn AbortSignalContext(&self, id: u64) -> Rc<dyn AbortSignalContext>;
    /// The AbortSignal a script value wraps, including one wrapped in
    /// another namespace.
    fn SignalFromValue(&self, value: &HostValue) -> Option<Rc<AbortSignal>>;
    /// Whether the Page bound the AbortSignal timeout task door.
    fn HasTimeoutScheduler(&self) -> bool;
}

/// Everything the fetch area borrows from the facade's wrapper store.
pub trait FetchBindingsHost: NativeWrapperStore + NativeEventWrappers + FetchExecutionContext {}
impl<T: ?Sized + NativeWrapperStore + NativeEventWrappers + FetchExecutionContext>
    FetchBindingsHost for T
{
}

/// The native `T` a script value wraps (V8 ToScriptWrappable plus a type
/// check), through this namespace's wrappers or a retained cross-namespace
/// reference.
pub fn NativeFromValue<T: Any>(
    store: &(impl NativeWrapperStore + ?Sized),
    value: &HostValue,
) -> Option<Rc<T>> {
    match value {
        HostValue::Object(value) => {
            let native: Rc<dyn Any> = store.ScriptObject(value.id)?;
            native.downcast().ok()
        }
        HostValue::Retained(..) => webapi_bindings::native_reference::RetainedNativeOwner::<T>(value),
        _ => None,
    }
}
