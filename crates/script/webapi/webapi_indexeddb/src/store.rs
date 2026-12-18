//! The Window's wrapper store as the IndexedDB area borrows it, and the
//! area's per-Window state (GlobalIndexedDB's supplement: the Window's
//! IDBFactory, its open connections and the requests and transactions
//! waiting on the backend).

use crate::database::IDBDatabase;
use crate::factory::IDBFactory;
use crate::request::IDBRequest;
use crate::transaction::IDBTransaction;
use indexed_db::IDBFactoryBackend;
use interaction::events::{EventClock, EventRef, EventTarget, ScopedEventListenerInvoker};
use interaction::script::{ScriptNativeObject, Value};
use javascript::javascript_runtime::{
    HostObjectRef, HostObjectTraceChange as C, HostValue, JavaScriptHostRuntime,
};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use webapi_bindings::wrapper_store::NativeObjectStore;

/// [ActiveScriptWrappable] root reason of a request, transaction or
/// connection with pending activity (as XMLHttpRequest's).
pub const PENDING_ACTIVITY_ROOT: u64 = 13;

/// One task on the Window's database-access task source
/// (TaskType::kDatabaseAccess).
pub type DatabaseTask = Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>;

/// The Window's wrapper store as the IndexedDB members borrow it. The
/// facade implements it for its Window store.
pub trait IndexedDBStore: NativeObjectStore<Native = dyn ScriptNativeObject> {
    /// The IndexedDB state of this Window.
    fn IndexedDBState(&self) -> &WindowIndexedDBState;
    /// This store, weakly (tasks outlive the call).
    fn WeakIndexedDBStore(&self) -> Weak<Self>
    where
        Self: Sized;
    /// A generic EventTarget of this realm for the native object bound at
    /// `id` (IDBRequest, IDBTransaction and IDBDatabase are EventTargets).
    fn CreateIDBEventTarget(&self, id: u64) -> Rc<EventTarget>;
    /// The embedding's event clock, once bound.
    fn IDBEventClock(&self) -> Option<Rc<dyn EventClock>>;
    /// Run `callback` with the Window's listener invoker over `runtime`.
    fn WithIDBEventInvocation(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        callback: &mut dyn FnMut(&dyn ScopedEventListenerInvoker),
    );
    /// Post `task` on the Window's database-access task source after
    /// `delay_ms`; false when the Window has no task runner.
    fn PostIDBTask(&self, delay_ms: u64, task: DatabaseTask) -> bool;
    /// The storage key of the Window's Document (its serialized origin);
    /// None for an opaque origin (SecurityOrigin::CanAccessDatabase fails:
    /// sandboxed frames, data: URLs).
    fn IDBStorageKey(&self) -> Option<String>;
    /// The process's IndexedDB backend (the browser side).
    fn IDBBackend(&self) -> Arc<dyn IDBFactoryBackend>;
    /// The native Event bound to the wrapper `id`.
    fn IDBBoundEvent(&self, id: u64) -> Option<EventRef>;
    /// Bind a script-constructed native Event to a new wrapper.
    fn BindIDBConstructedEvent(&self, event: &EventRef) -> u64;
    /// A script value a native keeps (traced through its owner's wrapper).
    fn IDBScriptValue(&self, value: HostValue) -> Value;
    /// The live host value behind a kept script value.
    fn IDBHostValue(&self, value: &Value) -> HostValue;
}

/// The IndexedDB state of one Window.
#[derive(Default)]
pub struct WindowIndexedDBState {
    /// GlobalIndexedDB::IdbFactory: created on the first `indexedDB` read.
    pub(crate) factory: RefCell<Option<Rc<IDBFactory>>>,
    /// The Window's open connections (their version change notifications
    /// are polled while any is open).
    pub(crate) databases: RefCell<Vec<Rc<IDBDatabase>>>,
    /// Transactions waiting for the backend's lock manager.
    pub(crate) waiting_transactions: RefCell<Vec<Rc<IDBTransaction>>>,
    /// Open / deleteDatabase requests waiting in a connection queue.
    pub(crate) factory_requests: RefCell<Vec<Rc<IDBRequest>>>,
    /// Whether the poll task is posted.
    pub(crate) poll_scheduled: Cell<bool>,
    /// Whether the connection watch task is posted.
    pub(crate) watch_scheduled: Cell<bool>,
    /// The wrappers rooted by pending activity.
    pub(crate) rooted: RefCell<HashSet<u64>>,
}

/// The native `T` bound to wrapper `id`.
pub(crate) fn Native<T: Any, S: IndexedDBStore>(store: &S, id: u64) -> Option<Rc<T>> {
    let object: Rc<dyn Any> = store.ScriptObject(id)?;
    object.downcast().ok()
}

/// The wrapper of `native` (created when it has none).
pub(crate) fn Wrapper<S: IndexedDBStore>(store: &S, native: Rc<dyn ScriptNativeObject>) -> HostObjectRef {
    HostObjectRef {
        id: store.EnsureObject(native),
    }
}

/// The wrapper of `native` as a script value of the Window's namespace.
pub(crate) fn WrapperValue<S: IndexedDBStore>(store: &S, native: Rc<dyn ScriptNativeObject>) -> HostValue {
    let id = store.EnsureObject(native);
    store.NativeValue(id)
}

/// A new EventTarget native bound to a new wrapper: `create` builds it
/// over its EventTarget.
pub(crate) fn CreateEventTargetNative<S: IndexedDBStore, T: ScriptNativeObject>(
    store: &S,
    create: impl FnOnce(Rc<EventTarget>) -> T,
) -> Rc<T> {
    let id = store.Allocate();
    let native = Rc::new(create(store.CreateIDBEventTarget(id)));
    store.StoreAt(id, native.clone());
    native
}

/// [ActiveScriptWrappable] HasPendingActivity: root or release `native`'s
/// wrapper.
pub(crate) fn UpdateActivity<S: IndexedDBStore>(
    store: &S,
    native: Rc<dyn ScriptNativeObject>,
    pending: bool,
) {
    let Some(id) = store.WrapperId(native.ScriptIdentity()) else {
        return;
    };
    let pending = pending && !store.IsContextDestroyed();
    let state = store.IndexedDBState();
    let changed = if pending {
        state.rooted.borrow_mut().insert(id)
    } else {
        state.rooted.borrow_mut().remove(&id)
    };
    if changed {
        store.Publish(vec![C::Root {
            id,
            reason: PENDING_ACTIVITY_ROOT,
            rooted: pending,
        }]);
    }
}

/// Post `task` on the Window's database-access task source, run with the
/// store alive and the Window's namespace entered.
pub(crate) fn PostTask<S: IndexedDBStore>(
    store: &Rc<S>,
    delay_ms: u64,
    task: impl FnOnce(&Rc<S>, &mut dyn JavaScriptHostRuntime) + 'static,
) -> bool {
    let weak = store.WeakIndexedDBStore();
    store.PostIDBTask(
        delay_ms,
        Box::new(move |runtime| {
            let Some(store) = weak.upgrade() else {
                return;
            };
            if store.IsContextDestroyed() {
                return;
            }
            let namespace = store.Namespace();
            let _scope = namespace
                .as_ref()
                .map(|namespace| runtime.EnterHostObjectNamespace(namespace));
            task(&store, runtime);
        }),
    )
}

/// ExecutionContext teardown (IDBFactory / IDBDatabase / IDBTransaction /
/// IDBRequest::ContextDestroyed): the Window's connections close, its
/// unfinished transactions abort and its queued requests are dropped from
/// the backend.
pub fn ContextDestroyed<S: IndexedDBStore>(store: &S) {
    let backend = store.IDBBackend();
    let state = store.IndexedDBState();
    for request in std::mem::take(&mut *state.factory_requests.borrow_mut()) {
        if let Some(id) = request.FactoryRequestId() {
            backend.CancelFactoryRequest(id);
        }
    }
    state.waiting_transactions.borrow_mut().clear();
    for database in std::mem::take(&mut *state.databases.borrow_mut()) {
        database.ContextDestroyed(&*backend);
    }
    state.rooted.borrow_mut().clear();
}
