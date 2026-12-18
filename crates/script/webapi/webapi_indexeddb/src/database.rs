//! IDBDatabase (modules/indexeddb/idb_database.{h,cc} at 6c1d401f): one
//! connection, its schema, its transactions, close() and the
//! versionchange event.

use crate::dom_string_list::DOMStringList;
use crate::object_store::IDBObjectStore;
use crate::store::{self, IndexedDBStore};
use crate::transaction::IDBTransaction;
use crate::value;
use crate::version_change_event::{self, IDBVersionChangeEvent};
use indexed_db::{
    ConnectionId, Durability, IDBDatabaseMetadata, IDBFactoryBackend, IDBKeyPath,
    IDBObjectStoreMetadata, TransactionMode,
};
use interaction::events::EventTarget;
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{HostValue, JavaScriptHostRuntime};
use std::any::Any;
use std::cell::{Cell, Ref, RefCell};
use std::rc::Rc;
use webapi_bindings::idl::{IDLException, IDLResult};

/// IDBDatabase::kNotVersionChangeTransactionErrorMessage and friends
/// (idb_database.cc:101-134).
pub const NOT_VERSION_CHANGE: &str = "The database is not running a version change transaction.";
pub const DATABASE_CLOSED: &str = "The database connection is closed.";

/// IDBDatabase.
pub struct IDBDatabase {
    pub(crate) target: Rc<EventTarget>,
    pub(crate) connection: ConnectionId,
    metadata: RefCell<IDBDatabaseMetadata>,
    close_pending: Cell<bool>,
    connection_closed: Cell<bool>,
    transactions: RefCell<Vec<Rc<IDBTransaction>>>,
    version_change_transaction: RefCell<Option<Rc<IDBTransaction>>>,
}

impl ScriptNativeObject for IDBDatabase {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "IDBDatabase"
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        Some(self.target.clone())
    }
    // IDBDatabase::Trace: version_change_transaction_, transactions_.
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        for transaction in self.transactions.borrow().iter() {
            visit(transaction.clone());
        }
    }
}

impl IDBDatabase {
    /// A new connection of the Window (IDBDatabase's constructor): kept in
    /// the Window's open connections, its wrapper rooted while open
    /// ([ActiveScriptWrappable] IDBDatabase::HasPendingActivity).
    pub(crate) fn Create<S: IndexedDBStore>(
        store: &Rc<S>,
        connection: ConnectionId,
        metadata: IDBDatabaseMetadata,
    ) -> Rc<Self> {
        let database = store::CreateEventTargetNative(&**store, |target| Self {
            target,
            connection,
            metadata: RefCell::new(metadata),
            close_pending: Cell::new(false),
            connection_closed: Cell::new(false),
            transactions: RefCell::new(Vec::new()),
            version_change_transaction: RefCell::new(None),
        });
        store.IndexedDBState().databases.borrow_mut().push(database.clone());
        store::UpdateActivity(&**store, database.clone(), true);
        WatchConnections(store);
        database
    }

    pub fn Metadata(&self) -> Ref<'_, IDBDatabaseMetadata> {
        self.metadata.borrow()
    }
    pub fn MetadataMut(&self) -> std::cell::RefMut<'_, IDBDatabaseMetadata> {
        self.metadata.borrow_mut()
    }
    pub(crate) fn SetMetadata(&self, metadata: IDBDatabaseMetadata) {
        *self.metadata.borrow_mut() = metadata;
    }
    pub fn IsClosePending(&self) -> bool {
        self.close_pending.get()
    }
    /// IDBDatabase::IsConnectionOpen.
    pub fn IsConnectionOpen(&self) -> bool {
        !self.connection_closed.get()
    }
    pub(crate) fn VersionChangeTransaction(&self) -> Option<Rc<IDBTransaction>> {
        self.version_change_transaction.borrow().clone()
    }

    /// IDBDatabase::TransactionCreated.
    pub(crate) fn TransactionCreated(&self, transaction: &Rc<IDBTransaction>) {
        self.transactions.borrow_mut().push(transaction.clone());
        if transaction.IsVersionChange() {
            *self.version_change_transaction.borrow_mut() = Some(transaction.clone());
        }
    }

    /// IDBDatabase::TransactionWillFinish.
    pub(crate) fn TransactionWillFinish(&self, transaction: &Rc<IDBTransaction>) {
        let mut slot = self.version_change_transaction.borrow_mut();
        if slot.as_ref().is_some_and(|current| Rc::ptr_eq(current, transaction)) {
            *slot = None;
        }
    }

    /// IDBDatabase::TransactionFinished: a pending close completes once the
    /// last transaction finished.
    pub(crate) fn TransactionFinished<S: IndexedDBStore>(self: &Rc<Self>, store: &Rc<S>, transaction: &Rc<IDBTransaction>) {
        self.TransactionWillFinish(transaction);
        self.transactions
            .borrow_mut()
            .retain(|other| !Rc::ptr_eq(other, transaction));
        if self.close_pending.get() && self.transactions.borrow().is_empty() {
            self.CloseConnection(store);
        }
    }

    /// IDBDatabase::close (idb_database.cc:550-561).
    pub(crate) fn Close<S: IndexedDBStore>(self: &Rc<Self>, store: &Rc<S>) {
        if self.close_pending.replace(true) {
            return;
        }
        if self.transactions.borrow().is_empty() {
            self.CloseConnection(store);
        }
    }

    /// IDBDatabase::CloseConnection: the backend connection closes and the
    /// Window stops watching it.
    fn CloseConnection<S: IndexedDBStore>(self: &Rc<Self>, store: &Rc<S>) {
        if self.connection_closed.replace(true) {
            return;
        }
        store.IDBBackend().CloseConnection(self.connection);
        store
            .IndexedDBState()
            .databases
            .borrow_mut()
            .retain(|other| !Rc::ptr_eq(other, self));
        store::UpdateActivity(&**store, self.clone(), false);
    }

    /// ExecutionContext teardown: the connection closes, its transactions
    /// are dropped (the backend aborts them).
    pub(crate) fn ContextDestroyed(&self, backend: &dyn IDBFactoryBackend) {
        self.close_pending.set(true);
        for transaction in std::mem::take(&mut *self.transactions.borrow_mut()) {
            transaction.ContextDestroyed();
        }
        *self.version_change_transaction.borrow_mut() = None;
        if !self.connection_closed.replace(true) {
            backend.CloseConnection(self.connection);
        }
    }

    /// IDBDatabase::transaction (idb_database.cc:422-513).
    pub(crate) fn Transaction<S: IndexedDBStore>(
        self: &Rc<Self>,
        store: &Rc<S>,
        store_names: &HostValue,
        mode: TransactionMode,
        durability: Durability,
    ) -> IDLResult<Rc<IDBTransaction>> {
        let Some((_, names)) = value::StringOrSequence(store_names) else {
            return Err(IDLException::TypeError(
                "Failed to execute 'transaction' on 'IDBDatabase': The provided value is not of type '(DOMString or sequence<DOMString>)'.".into(),
            ));
        };
        let mut scope: Vec<Vec<u16>> = names;
        scope.sort();
        scope.dedup();
        if self.version_change_transaction.borrow().is_some() {
            return Err(IDLException::DOM("InvalidStateError", "A version change transaction is running."));
        }
        if self.close_pending.get() {
            return Err(IDLException::DOM("InvalidStateError", "The database connection is closing."));
        }
        if !self.IsConnectionOpen() {
            return Err(IDLException::DOM("InvalidStateError", DATABASE_CLOSED));
        }
        if scope.is_empty() {
            return Err(IDLException::DOM("InvalidAccessError", "The storeNames parameter was empty."));
        }
        let mut ids = Vec::with_capacity(scope.len());
        {
            let metadata = self.metadata.borrow();
            for name in &scope {
                match metadata.FindObjectStoreId(name) {
                    Some(id) => ids.push(id),
                    None => {
                        return Err(IDLException::DOM(
                            "NotFoundError",
                            "One of the specified object stores was not found.",
                        ))
                    }
                }
            }
        }
        if mode == TransactionMode::VersionChange {
            return Err(IDLException::TypeError(
                "Failed to execute 'transaction' on 'IDBDatabase': The mode provided ('versionchange') is not one of 'readonly' or 'readwrite'.".into(),
            ));
        }
        let id = store
            .IDBBackend()
            .CreateTransaction(self.connection, &ids, mode, durability)
            .map_err(|error| IDLException::DOM("InvalidStateError", error.message))?;
        Ok(IDBTransaction::CreateNonVersionChange(store, id, self, scope, mode, durability))
    }

    /// IDBDatabase::createObjectStore (idb_database.cc:346-420).
    pub(crate) fn CreateObjectStore<S: IndexedDBStore>(
        self: &Rc<Self>,
        store: &Rc<S>,
        name: Vec<u16>,
        key_path: IDBKeyPath,
        auto_increment: bool,
    ) -> IDLResult<Rc<IDBObjectStore>> {
        let Some(transaction) = self.VersionChangeTransaction() else {
            return Err(IDLException::DOM("InvalidStateError", NOT_VERSION_CHANGE));
        };
        if !transaction.IsActive() {
            return Err(transaction.InactiveError());
        }
        if !key_path.IsNull() && !key_path.IsValid() {
            return Err(IDLException::DOM("SyntaxError", "The keyPath option is not a valid key path."));
        }
        if self.metadata.borrow().FindObjectStoreId(&name).is_some() {
            return Err(IDLException::DOM(
                "ConstraintError",
                "An object store with the specified name already exists.",
            ));
        }
        let empty_or_array = match &key_path {
            IDBKeyPath::String(path) => path.is_empty(),
            IDBKeyPath::Array(_) => true,
            IDBKeyPath::Null => false,
        };
        if auto_increment && empty_or_array {
            return Err(IDLException::DOM(
                "InvalidAccessError",
                "The autoIncrement option was set but the keyPath option was empty or an array.",
            ));
        }
        if !self.IsConnectionOpen() {
            return Err(IDLException::DOM("InvalidStateError", DATABASE_CLOSED));
        }
        let id = self.metadata.borrow().max_object_store_id + 1;
        let mut metadata = IDBObjectStoreMetadata::new(id, name.clone(), key_path, auto_increment);
        // The LevelDB backing store's kMinimumIndexId (idb_database.cc
        // 404-412).
        metadata.max_index_id = 30;
        store
            .IDBBackend()
            .CreateObjectStore(transaction.id, metadata.clone())
            .map_err(|error| IDLException::DOM("UnknownError", error.message))?;
        {
            let mut schema = self.metadata.borrow_mut();
            schema.object_stores.insert(id, metadata);
            schema.max_object_store_id = id;
        }
        Ok(transaction.ObjectStoreFor(id, &name))
    }

    /// IDBDatabase::deleteObjectStore (idb_database.cc:515-548).
    pub(crate) fn DeleteObjectStore<S: IndexedDBStore>(self: &Rc<Self>, store: &Rc<S>, name: &[u16]) -> IDLResult<()> {
        let Some(transaction) = self.VersionChangeTransaction() else {
            return Err(IDLException::DOM("InvalidStateError", NOT_VERSION_CHANGE));
        };
        if !transaction.IsActive() {
            return Err(transaction.InactiveError());
        }
        let Some(id) = self.metadata.borrow().FindObjectStoreId(name) else {
            return Err(IDLException::DOM("NotFoundError", "The specified object store was not found."));
        };
        if !self.IsConnectionOpen() {
            return Err(IDLException::DOM("InvalidStateError", DATABASE_CLOSED));
        }
        let _ = store.IDBBackend().DeleteObjectStore(transaction.id, id);
        transaction.ObjectStoreDeleted(id);
        self.metadata.borrow_mut().object_stores.remove(&id);
        Ok(())
    }

    /// IDBDatabase::objectStoreNames.
    pub(crate) fn ObjectStoreNames(&self) -> Rc<DOMStringList> {
        DOMStringList::new(self.metadata.borrow().ObjectStoreNames())
    }
}

/// IDBDatabaseCallbacks::VersionChange for the Window's connections:
/// IDBDatabase::OnVersionChange (idb_database.cc) fires `versionchange`
/// at each connection the backend asked to close.
pub(crate) fn DeliverVersionChanges<S: IndexedDBStore>(store: &Rc<S>, runtime: &mut dyn JavaScriptHostRuntime) {
    let backend = store.IDBBackend();
    let databases = store.IndexedDBState().databases.borrow().clone();
    for database in databases {
        let Some((old_version, new_version)) = backend.TakeVersionChange(database.connection) else {
            continue;
        };
        if database.IsClosePending() || !database.IsConnectionOpen() {
            continue;
        }
        let Some(clock) = store.IDBEventClock() else {
            continue;
        };
        let event = IDBVersionChangeEvent::Create(
            "versionchange",
            old_version.max(0) as u64,
            new_version.map(|version| version.max(0) as u64),
            clock.as_ref(),
        );
        let targets = [database.target.clone()];
        store.WithIDBEventInvocation(runtime, &mut |invoker| {
            version_change_event::Dispatch(&event, &targets, invoker);
        });
    }
}

/// Watch the Window's open connections for version change requests from
/// other Windows while any is open (the backend cannot post to this
/// Window's thread; see `indexed_db::backend`).
pub(crate) fn WatchConnections<S: IndexedDBStore>(store: &Rc<S>) {
    let state = store.IndexedDBState();
    if state.databases.borrow().is_empty() || state.watch_scheduled.replace(true) {
        return;
    }
    store::PostTask(store, 100, |store, runtime| {
        store.IndexedDBState().watch_scheduled.set(false);
        DeliverVersionChanges(store, runtime);
        WatchConnections(store);
    });
}
