//! IDBTransaction (modules/indexeddb/idb_transaction.{h,cc} at 6c1d401f):
//! the transaction lifecycle (active / inactive / committing / aborting /
//! finished), its request list, auto-commit, abort and the complete /
//! abort events.
//!
//! The backend runs a request's operation when the request is made (once
//! the backend's lock manager started the transaction; until then the
//! operations wait in order, as Chromium's backend task queue does), and
//! the result reaches script in a later task on the database-access task
//! source, in request order (IDBTransaction::EnqueueResult / OnResultReady).
//!
//! Deviation: Blink deactivates a new transaction at the end of the
//! creating task's microtask checkpoint (EnqueueEndOfMicrotaskCheckpointTask);
//! Rechrom's runtime has no end-of-checkpoint hook, so the deactivation is a
//! task posted when the transaction is created. Requests made later in the
//! creating task's promise jobs are accepted either way; requests made in a
//! task queued before that one are accepted where Blink would throw
//! TransactionInactiveError.

use crate::database::IDBDatabase;
use crate::dom_string_list::DOMStringList;
use crate::object_store::IDBObjectStore;
use crate::request::{self, IDBRequest, RequestResult};
use crate::store::{self, IndexedDBStore};
use crate::version_change_event::{self, CreateEvent};
use indexed_db::{
    Durability, IDBDatabaseMetadata, IDBError, IDBFactoryBackend, TransactionId, TransactionMode,
};
use interaction::events::EventTarget;
use interaction::script::{ScriptNativeObject, Value};
use javascript::javascript_runtime::JavaScriptHostRuntime;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

/// IDBTransaction::State.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransactionState {
    Active,
    Inactive,
    Committing,
    Aborting,
    Finished,
}

/// One backend operation of a request (the mojom IDBTransaction /
/// IDBDatabase call its IDBRequest waits on).
pub type Operation = Box<dyn FnOnce(&dyn IDBFactoryBackend, TransactionId) -> Result<RequestResult, IDBError>>;

/// An [`Operation`] of `operation` (its argument types inferred).
pub fn Op(
    operation: impl FnOnce(&dyn IDBFactoryBackend, TransactionId) -> Result<RequestResult, IDBError> + 'static,
) -> Operation {
    Box::new(operation)
}

/// IDBTransaction.
pub struct IDBTransaction {
    pub(crate) target: Rc<EventTarget>,
    pub(crate) id: TransactionId,
    pub(crate) database: Rc<IDBDatabase>,
    pub(crate) mode: TransactionMode,
    pub(crate) durability: Durability,
    /// The scope's store names (sorted; empty for versionchange).
    pub(crate) scope: Vec<Vec<u16>>,
    pub(crate) state: Cell<TransactionState>,
    /// Whether the backend's lock manager started the transaction.
    started: Cell<bool>,
    /// commit() (or auto-commit) before the transaction started.
    commit_when_started: Cell<bool>,
    queued: RefCell<VecDeque<(Rc<IDBRequest>, Operation)>>,
    /// request_list_: the requests whose results are not dispatched yet.
    requests: RefCell<Vec<Rc<IDBRequest>>>,
    error: RefCell<Option<(String, String)>>,
    error_value: RefCell<Option<Value>>,
    /// object_store_map_.
    object_stores: RefCell<Vec<Rc<IDBObjectStore>>>,
    /// The open request of a versionchange transaction.
    pub(crate) open_request: RefCell<Option<Rc<IDBRequest>>>,
    /// old_database_metadata_ of a versionchange transaction.
    old_metadata: Option<IDBDatabaseMetadata>,
}

impl ScriptNativeObject for IDBTransaction {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "IDBTransaction"
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        Some(self.target.clone())
    }
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        if let Some(value) = self.error_value.borrow().clone() {
            visit(value);
        }
    }
    // IDBTransaction::Trace: database_, error_, request_list_,
    // object_store_map_.
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        visit(self.database.clone());
        for store in self.object_stores.borrow().iter() {
            visit(store.clone());
        }
    }
}

impl IDBTransaction {
    /// IDBTransaction::CreateNonVersionChange (idb_transaction.cc:57-71,
    /// 85-116): active until the creating task ends.
    pub(crate) fn CreateNonVersionChange<S: IndexedDBStore>(
        store: &Rc<S>,
        id: TransactionId,
        database: &Rc<IDBDatabase>,
        scope: Vec<Vec<u16>>,
        mode: TransactionMode,
        durability: Durability,
    ) -> Rc<Self> {
        let transaction = store::CreateEventTargetNative(&**store, |target| Self {
            target,
            id,
            database: database.clone(),
            mode,
            durability,
            scope,
            state: Cell::new(TransactionState::Active),
            started: Cell::new(false),
            commit_when_started: Cell::new(false),
            queued: RefCell::new(VecDeque::new()),
            requests: RefCell::new(Vec::new()),
            error: RefCell::new(None),
            error_value: RefCell::new(None),
            object_stores: RefCell::new(Vec::new()),
            open_request: RefCell::new(None),
            old_metadata: None,
        });
        database.TransactionCreated(&transaction);
        store::UpdateActivity(&**store, transaction.clone(), true);
        // EnqueueEndOfMicrotaskCheckpointTask(SetActive(false)): see the
        // module comment.
        let deactivate = transaction.clone();
        store::PostTask(store, 0, move |store, _| {
            if deactivate.state.get() == TransactionState::Active {
                deactivate.SetActive(store, false);
            }
        });
        Self::TryStart(store, &transaction);
        transaction
    }

    /// IDBTransaction::CreateVersionChange (idb_transaction.cc:73-83,
    /// 118-139): inactive until the upgradeneeded event; the backend
    /// already started it.
    pub(crate) fn CreateVersionChange<S: IndexedDBStore>(
        store: &Rc<S>,
        id: TransactionId,
        database: &Rc<IDBDatabase>,
        open_request: &Rc<IDBRequest>,
        old_metadata: IDBDatabaseMetadata,
    ) -> Rc<Self> {
        let transaction = store::CreateEventTargetNative(&**store, |target| Self {
            target,
            id,
            database: database.clone(),
            mode: TransactionMode::VersionChange,
            durability: Durability::Default,
            scope: Vec::new(),
            state: Cell::new(TransactionState::Inactive),
            started: Cell::new(true),
            commit_when_started: Cell::new(false),
            queued: RefCell::new(VecDeque::new()),
            requests: RefCell::new(Vec::new()),
            error: RefCell::new(None),
            error_value: RefCell::new(None),
            object_stores: RefCell::new(Vec::new()),
            open_request: RefCell::new(Some(open_request.clone())),
            old_metadata: Some(old_metadata),
        });
        database.TransactionCreated(&transaction);
        store::UpdateActivity(&**store, transaction.clone(), true);
        transaction
    }

    pub fn IsActive(&self) -> bool {
        self.state.get() == TransactionState::Active
    }
    pub fn IsFinishing(&self) -> bool {
        matches!(self.state.get(), TransactionState::Committing | TransactionState::Aborting)
    }
    pub fn IsFinished(&self) -> bool {
        self.state.get() == TransactionState::Finished
    }
    pub fn IsReadOnly(&self) -> bool {
        self.mode == TransactionMode::ReadOnly
    }
    pub fn IsVersionChange(&self) -> bool {
        self.mode == TransactionMode::VersionChange
    }

    /// IDBTransaction::InactiveErrorMessage (idb_transaction.cc:651-664).
    pub fn InactiveErrorMessage(&self) -> &'static str {
        match self.state.get() {
            TransactionState::Active | TransactionState::Inactive => "The transaction is not active.",
            _ => "The transaction has finished.",
        }
    }

    /// The DOMException name and message a request made while inactive
    /// throws.
    pub fn InactiveError(&self) -> webapi_bindings::idl::IDLException {
        webapi_bindings::idl::IDLException::DOM("TransactionInactiveError", self.InactiveErrorMessage())
    }

    /// The object stores the transaction can name.
    pub fn ObjectStoreNames(&self) -> Vec<Vec<u16>> {
        if self.IsVersionChange() {
            self.database.Metadata().ObjectStoreNames()
        } else {
            self.scope.clone()
        }
    }

    /// IDBTransaction::objectStoreNames (idb_transaction.cc:632-641).
    pub fn ObjectStoreNamesList(&self) -> Rc<DOMStringList> {
        DOMStringList::new(self.ObjectStoreNames())
    }

    /// The transaction's IDBObjectStore for store `id` (object_store_map_),
    /// created on first use.
    pub(crate) fn ObjectStoreFor(self: &Rc<Self>, id: i64, name: &[u16]) -> Rc<IDBObjectStore> {
        if let Some(existing) = self
            .object_stores
            .borrow()
            .iter()
            .find(|store| store.id == id && !store.IsDeleted())
        {
            return existing.clone();
        }
        let store = IDBObjectStore::new(id, name.to_vec(), self.clone());
        self.object_stores.borrow_mut().push(store.clone());
        store
    }

    /// IDBTransaction::ObjectStoreDeleted: the store's instance in this
    /// transaction is marked deleted (an abort restores it).
    pub(crate) fn ObjectStoreDeleted(&self, id: i64) {
        for store in self.object_stores.borrow().iter() {
            if store.id == id {
                store.MarkDeleted();
            }
        }
    }

    /// The first error set (IDBTransaction::SetError).
    pub fn SetError(&self, error: (String, String)) {
        let mut slot = self.error.borrow_mut();
        if slot.is_none() {
            *slot = Some(error);
        }
    }

    /// IDBTransaction::error: the DOMException of the abort's cause.
    pub fn ErrorValue<S: IndexedDBStore>(self: &Rc<Self>, store: &S) -> javascript::javascript_runtime::HostValue {
        if let Some(value) = self.error_value.borrow().as_ref() {
            return store.IDBHostValue(value);
        }
        let Some((name, message)) = self.error.borrow().clone() else {
            return javascript::javascript_runtime::HostValue::Null(Default::default());
        };
        let value = store.Exception(&name, &message);
        *self.error_value.borrow_mut() = Some(store.IDBScriptValue(value.clone()));
        store.Trace(self.clone());
        value
    }

    /// IDBTransaction::RegisterRequest.
    pub(crate) fn RegisterRequest(&self, request: &Rc<IDBRequest>) {
        let mut requests = self.requests.borrow_mut();
        if !requests.iter().any(|existing| Rc::ptr_eq(existing, request)) {
            requests.push(request.clone());
        }
    }

    /// IDBTransaction::UnregisterRequest.
    pub(crate) fn UnregisterRequest(&self, request: &Rc<IDBRequest>) {
        self.requests.borrow_mut().retain(|existing| !Rc::ptr_eq(existing, request));
    }

    /// Run `operation` for `request` now when the transaction started, or
    /// once it starts (the backend's per-transaction task queue).
    pub(crate) fn Schedule<S: IndexedDBStore>(
        store: &Rc<S>,
        transaction: &Rc<Self>,
        request: &Rc<IDBRequest>,
        operation: Operation,
    ) {
        if transaction.started.get() {
            Self::Execute(store, transaction, request.clone(), operation);
        } else {
            transaction.queued.borrow_mut().push_back((request.clone(), operation));
            Self::TryStart(store, transaction);
        }
    }

    fn Execute<S: IndexedDBStore>(store: &Rc<S>, transaction: &Rc<Self>, request: Rc<IDBRequest>, operation: Operation) {
        let backend = store.IDBBackend();
        let outcome = operation(&*backend, transaction.id);
        // The mojo callback arrives as a task (IDBRequest::On* ->
        // EnqueueResult -> OnResultReady).
        store::PostTask(store, 0, move |store, runtime| {
            request::Deliver(store, runtime, &request, outcome);
        });
    }

    /// Ask the backend's lock manager to start the transaction; once
    /// started, its queued operations run in order and a requested commit
    /// follows. A transaction that cannot start yet waits in the Window's
    /// list, polled by `PollWaiting`.
    pub(crate) fn TryStart<S: IndexedDBStore>(store: &Rc<S>, transaction: &Rc<Self>) -> bool {
        if transaction.started.get() {
            return true;
        }
        if transaction.IsFinished() || transaction.state.get() == TransactionState::Aborting {
            return false;
        }
        if !store.IDBBackend().TryStartTransaction(transaction.id) {
            let state = store.IndexedDBState();
            let mut waiting = state.waiting_transactions.borrow_mut();
            if !waiting.iter().any(|other| Rc::ptr_eq(other, transaction)) {
                waiting.push(transaction.clone());
            }
            drop(waiting);
            SchedulePoll(store);
            return false;
        }
        transaction.started.set(true);
        store
            .IndexedDBState()
            .waiting_transactions
            .borrow_mut()
            .retain(|other| !Rc::ptr_eq(other, transaction));
        loop {
            let next = transaction.queued.borrow_mut().pop_front();
            let Some((request, operation)) = next else {
                break;
            };
            Self::Execute(store, transaction, request, operation);
        }
        if transaction.commit_when_started.get() {
            Self::CommitToBackend(store, transaction);
        }
        true
    }

    /// IDBTransaction::SetActive (idb_transaction.cc:322-335): deactivating
    /// with no request outstanding commits.
    pub(crate) fn SetActive<S: IndexedDBStore>(self: &Rc<Self>, store: &Rc<S>, active: bool) {
        if self.IsFinishing() || self.IsFinished() {
            return;
        }
        self.state.set(if active {
            TransactionState::Active
        } else {
            TransactionState::Inactive
        });
        if !active && self.requests.borrow().is_empty() {
            self.state.set(TransactionState::Committing);
            Self::CommitToBackend(store, self);
        }
    }

    /// IDBTransaction::commit (idb_transaction.cc:359-379).
    pub(crate) fn Commit<S: IndexedDBStore>(self: &Rc<Self>, store: &Rc<S>) -> webapi_bindings::idl::IDLResult<()> {
        use webapi_bindings::idl::IDLException;
        if self.IsFinishing() || self.IsFinished() {
            return Err(IDLException::DOM("InvalidStateError", "The transaction has finished."));
        }
        if self.state.get() == TransactionState::Inactive {
            return Err(IDLException::DOM("InvalidStateError", "The transaction is not active."));
        }
        if store.IsContextDestroyed() {
            return Ok(());
        }
        self.state.set(TransactionState::Committing);
        Self::CommitToBackend(store, self);
        Ok(())
    }

    /// remote_->Commit: the backend commits once the transaction started
    /// (after its queued operations); IDBTransaction::OnComplete, or OnAbort
    /// with the backend's error, arrives as a task.
    fn CommitToBackend<S: IndexedDBStore>(store: &Rc<S>, transaction: &Rc<Self>) {
        if !transaction.started.get() {
            transaction.commit_when_started.set(true);
            Self::TryStart(store, transaction);
            return;
        }
        let result = store.IDBBackend().Commit(transaction.id);
        let transaction = transaction.clone();
        match result {
            Ok(()) => {
                store::PostTask(store, 0, move |store, runtime| {
                    transaction.OnComplete(store, runtime);
                });
            }
            Err(error) => {
                transaction.SetError((error.code.Name().to_owned(), error.message));
                transaction.state.set(TransactionState::Aborting);
                store::PostTask(store, 0, move |store, runtime| {
                    transaction.OnAbort(store, runtime);
                });
            }
        }
    }

    /// IDBTransaction::abort (idb_transaction.cc:349-357).
    pub(crate) fn Abort<S: IndexedDBStore>(self: &Rc<Self>, store: &Rc<S>) -> webapi_bindings::idl::IDLResult<()> {
        if self.IsFinishing() || self.IsFinished() {
            return Err(webapi_bindings::idl::IDLException::DOM(
                "InvalidStateError",
                "The transaction has finished.",
            ));
        }
        self.StartAborting(store, None);
        Ok(())
    }

    /// IDBTransaction::StartAborting (idb_transaction.cc:471-501): revert
    /// the schema, abort the outstanding requests (each gets an AbortError
    /// in a task), and have the backend roll back; the abort event follows.
    pub(crate) fn StartAborting<S: IndexedDBStore>(self: &Rc<Self>, store: &Rc<S>, error: Option<(String, String)>) {
        if let Some(error) = error {
            self.SetError(error);
        }
        if self.IsFinished() || self.IsFinishing() {
            return;
        }
        self.state.set(TransactionState::Aborting);
        if store.IsContextDestroyed() {
            return;
        }
        self.RevertDatabaseMetadata();
        // AbortOutstandingRequests(queue_tasks).
        let requests = std::mem::take(&mut *self.requests.borrow_mut());
        for request in requests {
            request.Abort(store);
        }
        self.queued.borrow_mut().clear();
        store
            .IndexedDBState()
            .waiting_transactions
            .borrow_mut()
            .retain(|other| !Rc::ptr_eq(other, self));
        store.IDBBackend().Abort(self.id);
        let transaction = self.clone();
        store::PostTask(store, 0, move |store, runtime| {
            transaction.OnAbort(store, runtime);
        });
    }

    /// IDBTransaction::RevertDatabaseMetadata (idb_transaction.cc:713-746):
    /// a versionchange transaction's schema changes are undone; the stores
    /// it created are deleted.
    fn RevertDatabaseMetadata(&self) {
        let Some(old) = &self.old_metadata else {
            return;
        };
        for store in self.object_stores.borrow().iter() {
            if !old.object_stores.contains_key(&store.id) {
                store.MarkDeleted();
            } else {
                store.RevertDeleted(old);
            }
        }
        self.database.SetMetadata(old.clone());
    }

    /// IDBTransaction::OnComplete (idb_transaction.cc:456-469).
    fn OnComplete<S: IndexedDBStore>(self: &Rc<Self>, store: &Rc<S>, runtime: &mut dyn JavaScriptHostRuntime) {
        self.database.TransactionWillFinish(self);
        self.DispatchFinalEvent(store, runtime, "complete", false);
        self.Finished(store);
    }

    /// IDBTransaction::OnAbort (idb_transaction.cc:420-454).
    fn OnAbort<S: IndexedDBStore>(self: &Rc<Self>, store: &Rc<S>, runtime: &mut dyn JavaScriptHostRuntime) {
        if self.IsVersionChange() {
            self.database.Close(store);
        }
        self.database.TransactionWillFinish(self);
        self.DispatchFinalEvent(store, runtime, "abort", true);
        self.Finished(store);
    }

    /// IDBTransaction::DispatchEventInternal for the trusted complete /
    /// abort events (idb_transaction.cc:666-703): the transaction is
    /// finished before its listeners run; the event reaches the
    /// transaction and its connection.
    fn DispatchFinalEvent<S: IndexedDBStore>(
        self: &Rc<Self>,
        store: &Rc<S>,
        runtime: &mut dyn JavaScriptHostRuntime,
        event_type: &str,
        bubbles: bool,
    ) {
        self.state.set(TransactionState::Finished);
        if let Some(clock) = store.IDBEventClock() {
            let event = CreateEvent(event_type, bubbles, false, clock.as_ref());
            let targets = [self.target.clone(), self.database.target.clone()];
            store.WithIDBEventInvocation(runtime, &mut |invoker| {
                version_change_event::Dispatch(&event, &targets, invoker);
            });
        }
        let open_request = self.open_request.borrow().clone();
        if let Some(open_request) = open_request {
            // IDBOpenDBRequest::TransactionDidFinishAndDispatch: the open
            // request waits for its success / error again.
            open_request.TransactionDidFinishAndDispatch();
            crate::factory::PollFactoryRequest(store, &open_request, 0);
        }
    }

    /// IDBTransaction::Finished (idb_transaction.cc:748-770).
    fn Finished<S: IndexedDBStore>(self: &Rc<Self>, store: &Rc<S>) {
        self.database.TransactionFinished(store, self);
        // Drop the references to the IDBObjectStore and IDBIndex instances
        // held by this transaction.
        for object_store in std::mem::take(&mut *self.object_stores.borrow_mut()) {
            object_store.ClearIndexCache();
        }
        *self.open_request.borrow_mut() = None;
        store::UpdateActivity(&**store, self.clone(), false);
        PollWaiting(store);
    }

    /// ContextDestroyed: drop the queued operations and the requests.
    pub(crate) fn ContextDestroyed(&self) {
        self.state.set(TransactionState::Finished);
        self.queued.borrow_mut().clear();
        self.requests.borrow_mut().clear();
        self.object_stores.borrow_mut().clear();
        *self.open_request.borrow_mut() = None;
    }
}

/// Poll the Window's waiting transactions and factory requests again
/// soon (the backend answers its lock manager and connection queue by
/// polling; see `indexed_db::backend`).
pub(crate) fn SchedulePoll<S: IndexedDBStore>(store: &Rc<S>) {
    let state = store.IndexedDBState();
    if state.poll_scheduled.replace(true) {
        return;
    }
    store::PostTask(store, 4, |store, _| {
        store.IndexedDBState().poll_scheduled.set(false);
        PollWaiting(store);
    });
}

/// Start the Window's waiting transactions the backend now admits.
pub(crate) fn PollWaiting<S: IndexedDBStore>(store: &Rc<S>) {
    let waiting = store.IndexedDBState().waiting_transactions.borrow().clone();
    for transaction in waiting {
        IDBTransaction::TryStart(store, &transaction);
    }
}
