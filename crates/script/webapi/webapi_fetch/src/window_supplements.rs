//! The fetch area's supplements of the Window, each created on the first
//! read of its [SameObject] attribute and rooted for the context's lifetime
//! (the Window or its Navigator traces it): `window.scheduler`
//! (WindowOrWorkerScheduler::scheduler, the DOMScheduler supplement of the
//! ExecutionContext), `navigator.locks` (NavigatorLocks::locks),
//! `navigator.permissions` (NavigatorPermissions::permissions) and
//! `navigator.storage` (NavigatorStorageQuota::storage). The realm global
//! host answers their getters (webapi_window `window_calls::
//! ScriptSupplementGetter`) through the facade.

use crate::window_fetch::WindowFetchStore;
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{HostObjectTraceChange as C, HostValue};
use std::rc::Rc;

/// Root reason of a Window-owned supplement's wrapper (webapi_window's
/// WINDOW_OWNED_ROOT).
const WINDOW_OWNED_ROOT: u64 = 9;

/// The wrapper of the supplement of `interface` ("Scheduler",
/// "LockManager", "Permissions", "StorageManager"), `None` once the context
/// is destroyed or before the store's namespace exists.
pub fn Wrapper<S: WindowFetchStore>(store: &S, interface: &str) -> Option<HostValue> {
    if store.IsContextDestroyed() || store.WindowNamespace().is_none() {
        return None;
    }
    let state = store.FetchState();
    let object: Rc<dyn ScriptNativeObject> = match interface {
        "Scheduler" => crate::scheduler::SchedulerObject(store),
        "LockManager" => state.locks.Manager(),
        "Permissions" => state.permissions.Permissions(),
        "StorageManager" => state.storage.Manager(),
        _ => return None,
    };
    let id = store.EnsureObject(object);
    store.PublishChange(C::Root {
        id,
        reason: WINDOW_OWNED_ROOT,
        rooted: true,
    });
    Some(store.NativeValue(id))
}

/// ExecutionContext teardown releases the supplements' roots.
pub fn ContextDestroyed<S: WindowFetchStore>(store: &S) {
    let state = store.FetchState();
    let objects: [Option<Rc<dyn ScriptNativeObject>>; 4] = [
        state.scheduler.Existing().map(|object| object as Rc<dyn ScriptNativeObject>),
        state.locks.Existing().map(|object| object as Rc<dyn ScriptNativeObject>),
        state.permissions.Existing().map(|object| object as Rc<dyn ScriptNativeObject>),
        state.storage.Existing().map(|object| object as Rc<dyn ScriptNativeObject>),
    ];
    for object in objects.into_iter().flatten() {
        if let Some(id) = store.WrapperId(object.ScriptIdentity()) {
            store.PublishChange(C::Root {
                id,
                reason: WINDOW_OWNED_ROOT,
                rooted: false,
            });
        }
    }
}
