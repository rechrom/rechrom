//! The backend belongs to the profile. Each LocalDOMWindow owns its factory.
use super::*;
use indexed_db::IDBFactoryBackend;
use interaction::events::{EventClock, EventRef, EventTarget, ScopedEventListenerInvoker};
use interaction::script::Value;
use javascript::javascript_runtime::{HostObjectTraceChange as C, JavaScriptHostRuntime};
use std::{rc::Weak, sync::Arc};
use webapi_indexeddb::{IndexedDBStore, WindowIndexedDBState};

pub struct IndexedDB(pub Arc<dyn IDBFactoryBackend>);

impl IndexedDB {
    pub fn new(profile: Option<&std::path::Path>) -> Self {
        Self(Arc::new(match profile {
            Some(path) => indexed_db::IndexedDBContext::OnDisk(path.join("IndexedDB")),
            None => indexed_db::IndexedDBContext::new(),
        }))
    }
}
impl WebApiFeature for IndexedDB {
    fn install(self, registry: &mut WebApiRegistry) {
        use webapi_indexeddb::bindings::*;
        registry.bindings(INTERFACES, BOOTSTRAP_SOURCE);
        registry.readonly("Window", "indexedDB");
        registry.window(move |store| {
            Rc::new_cyclic(|weak| Database {
                store,
                backend: self.0.clone(),
                state: Default::default(),
                weak: weak.clone(),
            })
        });
    }
}

struct Database {
    store: Rc<WindowWrapperStore>,
    backend: Arc<dyn IDBFactoryBackend>,
    state: WindowIndexedDBState,
    weak: Weak<Self>,
}

impl NativeObjectStore for Database {
    type Native = dyn ScriptNativeObject;
    fn Wrappers(&self) -> &WrapperStore<Self::Native> {
        self.store.Wrappers()
    }
}
impl IndexedDBStore for Database {
    fn IndexedDBState(&self) -> &WindowIndexedDBState {
        &self.state
    }
    fn WeakIndexedDBStore(&self) -> Weak<Self> {
        self.weak.clone()
    }
    fn IDBBackend(&self) -> Arc<dyn IDBFactoryBackend> {
        self.backend.clone()
    }
    fn CreateIDBEventTarget(&self, id: u64) -> Rc<EventTarget> {
        self.store.CreateEventTarget(id)
    }
    fn IDBEventClock(&self) -> Option<Rc<dyn EventClock>> {
        self.store.EventClock()
    }
    fn WithIDBEventInvocation(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        callback: &mut dyn FnMut(&dyn ScopedEventListenerInvoker),
    ) {
        self.store.WithEventInvocation(runtime, callback)
    }
    fn PostIDBTask(&self, delay_ms: u64, task: webapi_indexeddb::DatabaseTask) -> bool {
        self.store.ScheduleTask(delay_ms, task)
    }
    fn IDBStorageKey(&self) -> Option<String> {
        self.store.StorageKey()
    }
    fn IDBBoundEvent(&self, id: u64) -> Option<EventRef> {
        self.store.BoundEvent(id)
    }
    fn BindIDBConstructedEvent(&self, event: &EventRef) -> u64 {
        self.store.BindConstructedEvent(event)
    }
    fn IDBScriptValue(&self, v: HostValue) -> Value {
        self.store.ScriptValue(v)
    }
    fn IDBHostValue(&self, v: &Value) -> HostValue {
        self.store.HostValue(v)
    }
}

impl Database {
    /// GlobalIndexedDB::indexedDB (global_indexed_db.cc:24-33): the
    /// Window's one IDBFactory, whose wrapper the Window keeps.
    fn IndexedDBFactoryValue(&self) -> HostResult {
        let factory = webapi_indexeddb::FactoryOf(self);
        let id = self.EnsureObject(factory);
        self.Wrappers().Publish(vec![C::Root {
            id,
            reason: webapi_window::window_members::WINDOW_OWNED_ROOT,
            rooted: !self.Wrappers().IsContextDestroyed(),
        }]);
        HostResult {
            value: self.NativeValue(id),
            ..Default::default()
        }
    }
}

impl WindowSupplement for Database {
    fn prepare(
        self: Rc<Self>,
        call: &HostCall<'_>,
        local: &LocalObject<'_>,
    ) -> Option<HostContinuation> {
        if attribute(call, "Window", "indexedDB")
            && matches!(call.arguments.first(),Some(HostValue::Object(o)) if o.id == 0)
        {
            return Some(Box::new(move |_| self.IndexedDBFactoryValue()));
        }
        webapi_indexeddb::PrepareIndexedDBMember(&self, call, local)
    }
    fn implements(&self, receiver: u64, interface: &str) -> Option<bool> {
        webapi_indexeddb::Implements(self, receiver, interface)
    }
    fn context_destroyed(&self) {
        webapi_indexeddb::ContextDestroyed(self);
    }
}
