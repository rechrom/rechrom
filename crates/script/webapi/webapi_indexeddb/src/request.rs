//! IDBRequest and IDBOpenDBRequest (modules/indexeddb/idb_request.{h,cc},
//! idb_open_db_request.{h,cc} at 6c1d401f): the request's result or
//! error, its ready state, and the success / error / blocked /
//! upgradeneeded dispatch along request -> transaction -> connection.

use crate::cursor::IDBCursor;
use crate::database::IDBDatabase;
use crate::index::IDBIndex;
use crate::object_store::IDBObjectStore;
use crate::store::{self, IndexedDBStore};
use crate::transaction::IDBTransaction;
use crate::value;
use crate::version_change_event::{self, CreateEvent, DispatchOutcome};
use indexed_db::{FactoryRequestId, IDBError, IDBKey, IDBRecord};
use interaction::events::{EventRef, EventTarget};
use interaction::script::{ScriptNativeObject, Value};
use javascript::javascript_runtime::{HostValue, JavaScriptHostRuntime, JavaScriptNull};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

/// IDBRequest::Source: what the request reads.
#[derive(Clone)]
pub enum RequestSource {
    None,
    ObjectStore(Rc<IDBObjectStore>),
    Index(Rc<IDBIndex>),
    Cursor(Rc<IDBCursor>),
}

/// A stored value a result carries (IDBValue): its bytes and, for an
/// auto-increment store with an inline key path, the primary key to inject
/// at that path before script sees it.
#[derive(Clone)]
pub struct StoredValue {
    pub bytes: Arc<[u8]>,
    pub primary_key: IDBKey,
    pub inject: Option<Vec<u16>>,
}

impl StoredValue {
    /// IDBValue -> script value (deserialized, the key injected).
    pub fn ToValue(&self, runtime: &mut dyn JavaScriptHostRuntime) -> HostValue {
        match &self.inject {
            Some(path) => value::DeserializeInjecting(runtime, &self.bytes, &self.primary_key, path),
            None => value::Deserialize(runtime, &self.bytes),
        }
    }
}

/// IDBAny: what a request's result holds.
#[derive(Clone)]
pub enum RequestResult {
    Undefined,
    /// null (a cursor past its end).
    Null,
    Key(IDBKey),
    Value(StoredValue),
    Values(Vec<StoredValue>),
    Keys(Vec<IDBKey>),
    Number(f64),
    Cursor(Rc<IDBCursor>),
    /// A cursor's next record, set on the cursor when the success event is
    /// dispatched (IDBCursor::SetValueReady).
    CursorRecord(Rc<IDBCursor>, IDBRecord),
    Database(Rc<IDBDatabase>),
}

/// What kind of request this is.
#[derive(Clone)]
pub enum RequestKind {
    Normal,
    /// IDBOpenDBRequest of open() (`delete` false) or deleteDatabase().
    Open {
        name: Vec<u16>,
        version: i64,
        delete: bool,
    },
}

/// IDBRequest / IDBOpenDBRequest.
pub struct IDBRequest {
    pub(crate) target: Rc<EventTarget>,
    pub(crate) kind: RequestKind,
    pub(crate) source: RequestSource,
    pub(crate) transaction: RefCell<Option<Rc<IDBTransaction>>>,
    factory_request: Cell<Option<FactoryRequestId>>,
    /// ready_state_ == DONE.
    done: Cell<bool>,
    result: RefCell<Option<RequestResult>>,
    /// The result's script value ([CachedAttribute=isResultDirty]).
    result_value: RefCell<Option<Value>>,
    error: RefCell<Option<(String, String)>>,
    error_value: RefCell<Option<Value>>,
    aborted: Cell<bool>,
    prevent_propagation: Cell<bool>,
    pending_cursor: RefCell<Option<Rc<IDBCursor>>>,
    pub(crate) blocked_fired: Cell<bool>,
    has_pending_activity: Cell<bool>,
}

impl ScriptNativeObject for IDBRequest {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        match self.kind {
            RequestKind::Normal => "IDBRequest",
            RequestKind::Open { .. } => "IDBOpenDBRequest",
        }
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        Some(self.target.clone())
    }
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        if let Some(value) = self.result_value.borrow().clone() {
            visit(value);
        }
        if let Some(value) = self.error_value.borrow().clone() {
            visit(value);
        }
    }
    // IDBRequest::Trace: source_, transaction_, result_, pending_cursor_.
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        match &self.source {
            RequestSource::ObjectStore(store) => visit(store.clone()),
            RequestSource::Index(index) => visit(index.clone()),
            RequestSource::Cursor(cursor) => visit(cursor.clone()),
            RequestSource::None => {}
        }
        if let Some(transaction) = self.transaction.borrow().clone() {
            visit(transaction);
        }
        match self.result.borrow().as_ref() {
            Some(RequestResult::Cursor(cursor)) => visit(cursor.clone()),
            Some(RequestResult::Database(database)) => visit(database.clone()),
            _ => {}
        }
    }
}

impl IDBRequest {
    /// IDBRequest::Create (idb_request.cc:208-269): pending, registered in
    /// its transaction.
    pub(crate) fn Create<S: IndexedDBStore>(
        store: &Rc<S>,
        source: RequestSource,
        transaction: Option<&Rc<IDBTransaction>>,
        kind: RequestKind,
    ) -> Rc<Self> {
        let request = store::CreateEventTargetNative(&**store, |target| Self {
            target,
            kind,
            source,
            transaction: RefCell::new(transaction.cloned()),
            factory_request: Cell::new(None),
            done: Cell::new(false),
            result: RefCell::new(None),
            result_value: RefCell::new(None),
            error: RefCell::new(None),
            error_value: RefCell::new(None),
            aborted: Cell::new(false),
            prevent_propagation: Cell::new(false),
            pending_cursor: RefCell::new(None),
            blocked_fired: Cell::new(false),
            has_pending_activity: Cell::new(true),
        });
        if let Some(transaction) = transaction {
            transaction.RegisterRequest(&request);
        }
        store::UpdateActivity(&**store, request.clone(), true);
        request
    }

    pub fn IsDone(&self) -> bool {
        self.done.get()
    }
    pub(crate) fn FactoryRequestId(&self) -> Option<FactoryRequestId> {
        self.factory_request.get()
    }
    pub(crate) fn SetFactoryRequestId(&self, id: FactoryRequestId) {
        self.factory_request.set(Some(id));
    }
    /// IDBRequest::PreventPropagation (createIndex's population request).
    pub(crate) fn PreventPropagation(&self) {
        self.prevent_propagation.set(true);
    }
    pub(crate) fn Transaction(&self) -> Option<Rc<IDBTransaction>> {
        self.transaction.borrow().clone()
    }
    pub(crate) fn ResultDatabase(&self) -> Option<Rc<IDBDatabase>> {
        match self.result.borrow().as_ref() {
            Some(RequestResult::Database(database)) => Some(database.clone()),
            _ => None,
        }
    }
    pub(crate) fn SetResult(&self, result: Option<RequestResult>) {
        *self.result.borrow_mut() = result;
        *self.result_value.borrow_mut() = None;
    }

    /// IDBRequest::result (idb_request.cc:281-304): the result's script
    /// value, created on the first read after it changed.
    pub(crate) fn ResultValue<S: IndexedDBStore>(
        self: &Rc<Self>,
        store: &S,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> webapi_bindings::idl::IDLResult<HostValue> {
        if !self.done.get() {
            return Err(webapi_bindings::idl::IDLException::DOM(
                "InvalidStateError",
                "The request has not finished.",
            ));
        }
        if let Some(value) = self.result_value.borrow().as_ref() {
            return Ok(store.IDBHostValue(value));
        }
        let result = self.result.borrow().clone();
        let value = match result {
            None | Some(RequestResult::Null) => HostValue::Null(JavaScriptNull),
            Some(RequestResult::Undefined) => HostValue::Undefined(Default::default()),
            Some(RequestResult::Key(key)) => value::KeyToValue(runtime, &key),
            Some(RequestResult::Value(stored)) => stored.ToValue(runtime),
            Some(RequestResult::Values(values)) => {
                HostValue::Array(values.iter().map(|stored| stored.ToValue(runtime)).collect())
            }
            Some(RequestResult::Keys(keys)) => {
                HostValue::Array(keys.iter().map(|key| value::KeyToValue(runtime, key)).collect())
            }
            Some(RequestResult::Number(number)) => HostValue::Number(number),
            Some(RequestResult::Cursor(cursor)) | Some(RequestResult::CursorRecord(cursor, _)) => {
                store::WrapperValue(store, cursor)
            }
            Some(RequestResult::Database(database)) => store::WrapperValue(store, database),
        };
        // An Array of values is a new object; keep it so every read returns
        // the same one, as Blink's cached attribute does.
        let keep = matches!(
            value,
            HostValue::JavaScriptValue(_) | HostValue::Array(_) | HostValue::Bytes(_)
        );
        if keep {
            let kept = store.IDBScriptValue(value);
            *self.result_value.borrow_mut() = Some(kept.clone());
            store.Trace(self.clone());
            return Ok(store.IDBHostValue(&kept));
        }
        Ok(value)
    }

    /// IDBRequest::error (idb_request.cc:306-314).
    pub(crate) fn ErrorValue<S: IndexedDBStore>(self: &Rc<Self>, store: &S) -> webapi_bindings::idl::IDLResult<HostValue> {
        if !self.done.get() {
            return Err(webapi_bindings::idl::IDLException::DOM(
                "InvalidStateError",
                "The request has not finished.",
            ));
        }
        if let Some(value) = self.error_value.borrow().as_ref() {
            return Ok(store.IDBHostValue(value));
        }
        let Some((name, message)) = self.error.borrow().clone() else {
            return Ok(HostValue::Null(JavaScriptNull));
        };
        let error = store.Exception(&name, &message);
        *self.error_value.borrow_mut() = Some(store.IDBScriptValue(error.clone()));
        store.Trace(self.clone());
        Ok(error)
    }

    /// IDBRequest::source (idb_request.cc:316-320).
    pub(crate) fn SourceValue<S: IndexedDBStore>(&self, store: &S) -> HostValue {
        match &self.source {
            RequestSource::None => HostValue::Null(JavaScriptNull),
            RequestSource::ObjectStore(object_store) => store::WrapperValue(store, object_store.clone()),
            RequestSource::Index(index) => store::WrapperValue(store, index.clone()),
            RequestSource::Cursor(cursor) => store::WrapperValue(store, cursor.clone()),
        }
    }

    /// IDBRequest::SetPendingCursor (idb_request.cc:374-387): the cursor's
    /// request waits for its next record again.
    pub(crate) fn SetPendingCursor<S: IndexedDBStore>(self: &Rc<Self>, store: &S, cursor: &Rc<IDBCursor>) {
        self.has_pending_activity.set(true);
        *self.pending_cursor.borrow_mut() = Some(cursor.clone());
        self.SetResult(None);
        self.done.set(false);
        *self.error.borrow_mut() = None;
        *self.error_value.borrow_mut() = None;
        if let Some(transaction) = self.Transaction() {
            transaction.RegisterRequest(self);
        }
        store::UpdateActivity(store, self.clone(), true);
    }

    /// IDBRequest::Abort (idb_request.cc:336-364): an AbortError in a
    /// queued task, unless the result was already delivered.
    pub(crate) fn Abort<S: IndexedDBStore>(self: &Rc<Self>, store: &Rc<S>) {
        if self.done.get() || self.aborted.get() {
            return;
        }
        self.aborted.set(true);
        let request = self.clone();
        store::PostTask(store, 0, move |store, runtime| {
            SendError(
                store,
                runtime,
                &request,
                (
                    "AbortError".into(),
                    "The transaction was aborted, so the request cannot be fulfilled.".into(),
                ),
                true,
            );
        });
    }

    /// IDBRequest::TransactionDidFinishAndDispatch (idb_request.cc:924-936).
    pub(crate) fn TransactionDidFinishAndDispatch(&self) {
        *self.transaction.borrow_mut() = None;
        self.done.set(false);
    }

    /// IDBRequest::readyState.
    pub fn ReadyStateDone(&self) -> bool {
        self.done.get()
    }

    /// ContextDestroyed (idb_request.cc:784-799).
    pub(crate) fn ContextDestroyed(&self) {
        self.aborted.set(true);
        *self.pending_cursor.borrow_mut() = None;
    }
}

/// A result or error of a request's backend operation, in its task.
pub(crate) fn Deliver<S: IndexedDBStore>(
    store: &Rc<S>,
    runtime: &mut dyn JavaScriptHostRuntime,
    request: &Rc<IDBRequest>,
    outcome: Result<RequestResult, IDBError>,
) {
    match outcome {
        Ok(result) => SendResult(store, runtime, request, result),
        // IDBRequest::HandleError (idb_request.cc:625-652).
        Err(error) => SendError(store, runtime, request, (error.code.Name().to_owned(), error.message), false),
    }
}

/// IDBRequest::CanStillSendResult (idb_request.cc:411-426).
fn CanStillSendResult<S: IndexedDBStore>(store: &S, request: &IDBRequest) -> bool {
    !store.IsContextDestroyed() && !request.aborted.get()
}

/// IDBRequest::SendResult (idb_request.cc:717-729, SendResultValue and
/// SendResultAdvanceCursor): store the result and fire `success`.
pub(crate) fn SendResult<S: IndexedDBStore>(
    store: &Rc<S>,
    runtime: &mut dyn JavaScriptHostRuntime,
    request: &Rc<IDBRequest>,
    result: RequestResult,
) {
    if !CanStillSendResult(&**store, request) {
        return;
    }
    let pending = request.pending_cursor.borrow_mut().take();
    // Cursor properties change when the success event is dispatched
    // (IDBCursor::SetValueReady).
    let result = match result {
        RequestResult::CursorRecord(cursor, record) => {
            cursor.SetValueReady(record);
            RequestResult::Cursor(cursor)
        }
        RequestResult::Null => {
            if let Some(cursor) = pending {
                cursor.Close();
            }
            RequestResult::Null
        }
        result => result,
    };
    request.SetResult(Some(result));
    let Some(clock) = store.IDBEventClock() else {
        return;
    };
    DispatchEvent(store, runtime, request, CreateEvent("success", false, false, clock.as_ref()), "success");
}

/// IDBRequest::SendError (idb_request.cc:610-623): store the error and fire
/// a cancelable, bubbling `error`.
pub(crate) fn SendError<S: IndexedDBStore>(
    store: &Rc<S>,
    runtime: &mut dyn JavaScriptHostRuntime,
    request: &Rc<IDBRequest>,
    error: (String, String),
    force: bool,
) {
    if store.IsContextDestroyed() || (request.aborted.get() && !force) {
        return;
    }
    *request.error.borrow_mut() = Some(error);
    *request.error_value.borrow_mut() = None;
    request.SetResult(Some(RequestResult::Undefined));
    *request.pending_cursor.borrow_mut() = None;
    let Some(clock) = store.IDBEventClock() else {
        return;
    };
    DispatchEvent(store, runtime, request, CreateEvent("error", true, true, clock.as_ref()), "error");
}

/// IDBRequest::DispatchEventInternal for a trusted event
/// (idb_request.cc:809-922; IDBOpenDBRequest's at idb_open_db_request.cc
/// 314-336): the transaction is active while the listeners run, an
/// uncaught exception or an unhandled error aborts it, and deactivating it
/// afterwards may commit.
pub(crate) fn DispatchEvent<S: IndexedDBStore>(
    store: &Rc<S>,
    runtime: &mut dyn JavaScriptHostRuntime,
    request: &Rc<IDBRequest>,
    event: EventRef,
    event_type: &str,
) {
    if event_type != "blocked" {
        request.done.set(true);
    }
    let transaction = request.Transaction();
    let is_error = event_type == "error";
    let set_transaction_active = transaction.is_some()
        && (event_type == "success" || event_type == "upgradeneeded" || (is_error && !request.aborted.get()));
    if let Some(transaction) = &transaction {
        if set_transaction_active {
            transaction.SetActive(store, true);
        }
        // Unregister before the listeners run: a cursor's continue() in
        // the handler reuses this request (crbug.com/724109).
        if request.done.get() {
            transaction.UnregisterRequest(request);
        }
    }
    let mut targets = vec![request.target.clone()];
    if let Some(transaction) = &transaction {
        if !request.prevent_propagation.get() {
            targets.push(transaction.target.clone());
            targets.push(transaction.database.target.clone());
        }
    }
    let mut outcome = DispatchOutcome {
        canceled: false,
        listeners_threw: false,
    };
    store.WithIDBEventInvocation(runtime, &mut |invoker| {
        outcome = version_change_event::Dispatch(&event, &targets, invoker);
    });
    if let Some(transaction) = &transaction {
        if !request.aborted.get() {
            if outcome.listeners_threw {
                transaction.StartAborting(
                    store,
                    Some(("AbortError".into(), "Uncaught exception in event handler.".into())),
                );
            } else if is_error && !outcome.canceled {
                let error = request.error.borrow().clone();
                transaction.StartAborting(store, error);
            }
        }
        if set_transaction_active {
            transaction.SetActive(store, false);
        }
    }
    // An upgradeneeded event is always followed by success or error.
    if request.done.get() && event_type != "upgradeneeded" && request.pending_cursor.borrow().is_none() {
        request.has_pending_activity.set(false);
        store::UpdateActivity(&**store, request.clone(), false);
    }
}
