//! IndexedDB's facade wiring: the Window store lent to the IndexedDB area
//! (`webapi_indexeddb::IndexedDBStore`), the routing of its generated
//! calls, its receiver brand checks and Window.indexedDB
//! (GlobalIndexedDB::indexedDB, a host member of the generated Window).
//!
//! The backend is the Page's (`DOMBindingsHost::indexed_db`, the
//! process's browser-side IndexedDB); a Window outside a Page keeps its own
//! in-memory one.
use super::*;
use indexed_db::IDBFactoryBackend;
use webapi_indexeddb::{IndexedDBStore, WindowIndexedDBState};

impl IndexedDBStore for WindowWrapperStore {
    fn IndexedDBState(&self) -> &WindowIndexedDBState {
        &self.indexeddb
    }
    fn WeakIndexedDBStore(&self) -> Weak<Self> {
        self.self_.clone()
    }
    fn CreateIDBEventTarget(&self, id: u64) -> Rc<EventTarget> {
        self.events.CreateEventTarget(id)
    }
    fn IDBEventClock(&self) -> Option<Rc<dyn EventClock>> {
        self.events.Clock()
    }
    // Two areas: IndexedDB's events run in the events area's invocations.
    fn WithIDBEventInvocation(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        callback: &mut dyn FnMut(&dyn ScopedEventListenerInvoker),
    ) {
        callback(&Invocation::new(self, runtime, None));
    }
    /// TaskType::kDatabaseAccess: the Window's host task queue (the Page's
    /// timeout door).
    fn PostIDBTask(&self, delay_ms: u64, task: webapi_indexeddb::DatabaseTask) -> bool {
        if delay_ms == 0 {
            self.PostWindowTask(task)
        } else {
            self.PostDelayedWindowTask(delay_ms, task)
        }
    }
    /// The storage key of the Window's Document: its origin, unless opaque
    /// (SecurityOrigin::CanAccessDatabase).
    fn IDBStorageKey(&self) -> Option<String> {
        let document = self.events.Document().borrow().upgrade()?;
        let owner = document.borrow();
        let origin = owner.GetDocument().SecurityContext().Origin();
        if origin.IsOpaque() {
            None
        } else {
            Some(origin.ToString())
        }
    }
    fn IDBBackend(&self) -> Arc<dyn IDBFactoryBackend> {
        self.indexeddb_backend
            .borrow_mut()
            .get_or_insert_with(|| Arc::new(indexed_db::InMemoryIndexedDB::new()) as Arc<dyn IDBFactoryBackend>)
            .clone()
    }
    fn IDBBoundEvent(&self, id: u64) -> Option<EventRef> {
        self.events.Events().borrow().NativeEvent(id)
    }
    fn BindIDBConstructedEvent(&self, event: &EventRef) -> u64 {
        self.events.Events().borrow_mut().BindConstructedNative(event, || self.Allocate())
    }
    fn IDBScriptValue(&self, value_: HostValue) -> Value {
        value(value_)
    }
    fn IDBHostValue(&self, script: &Value) -> HostValue {
        host(script)
    }
}

impl WindowWrapperStore {
    /// Bind the Page's IndexedDB backend (once per Window).
    fn BindIndexedDBBackend(&self, backend: Option<Arc<dyn IDBFactoryBackend>>) {
        let Some(backend) = backend else {
            return;
        };
        let mut slot = self.indexeddb_backend.borrow_mut();
        if slot.is_none() {
            *slot = Some(backend);
        }
    }

    /// GlobalIndexedDB::indexedDB (global_indexed_db.cc:24-33): the
    /// Window's one IDBFactory, whose wrapper the Window keeps.
    fn IndexedDBFactoryValue(&self) -> HostResult {
        let factory = webapi_indexeddb::FactoryOf(self);
        let id = self.EnsureObject(factory);
        self.wrappers.Publish(vec![C::Root {
            id,
            reason: webapi_window::window_members::WINDOW_OWNED_ROOT,
            rooted: !self.wrappers.IsContextDestroyed(),
        }]);
        HostResult {
            value: self.NativeValue(id),
            ..Default::default()
        }
    }
}

impl DOMJavaScriptBindings {
    /// The generated IDBFactory / IDBRequest / IDBDatabase / IDBTransaction /
    /// IDBObjectStore / IDBIndex / IDBCursor / IDBKeyRange /
    /// IDBVersionChangeEvent / DOMStringList members
    /// (`webapi_indexeddb::members`).
    pub(in crate::dom_bindings) fn PrepareIndexedDBMember(
        &self,
        call: &HostCall<'_>,
        local: &dyn Fn(&HostValue) -> Option<u64>,
    ) -> Option<HostContinuation> {
        self.window_store
            .BindIndexedDBBackend(self.services.host.indexed_db.clone());
        webapi_indexeddb::PrepareIndexedDBMember(&self.window_store, call, local)
    }

    /// The IndexedDB area's receiver brand checks.
    pub(in crate::dom_bindings) fn IndexedDBImplements(
        &self,
        receiver: HostObjectId,
        interface: &str,
    ) -> Option<bool> {
        webapi_indexeddb::Implements(&*self.window_store, receiver, interface)
    }

    /// Window.indexedDB (window_or_worker_global_scope_indexed_database.idl).
    pub(in crate::dom_bindings) fn PrepareIndexedDBGetter(&self) -> HostContinuation {
        self.window_store
            .BindIndexedDBBackend(self.services.host.indexed_db.clone());
        let owner = self.window_store.clone();
        Box::new(move |_| owner.IndexedDBFactoryValue())
    }
}
