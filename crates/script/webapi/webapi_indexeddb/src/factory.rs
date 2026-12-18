//! IDBFactory (modules/indexeddb/idb_factory.{h,cc}, global_indexed_db.cc
//! and the IDBFactoryClient callbacks of idb_open_db_request.cc at
//! 6c1d401f): open / deleteDatabase through the backend's connection queue,
//! databases() and cmp().
//!
//! Access: IDBFactory::OpenInternal / DeleteDatabaseInternal /
//! GetDatabaseInfo throw a SecurityError when the context's
//! SecurityOrigin::CanAccessDatabase fails, i.e. for an opaque origin
//! (sandboxed frames, data: URLs; security_origin.h CanAccessDatabase is
//! !IsOpaque()). file: URLs are not opaque and may use IndexedDB, as in
//! Chromium (which counts WebFeature::kFileAccessedDatabase). The
//! embedder's storage permission (AllowIndexedDB / ContentSettingsClient)
//! always allows in Rechrom.

use crate::database::{self, IDBDatabase};
use crate::request::{self, IDBRequest, RequestKind, RequestResult, RequestSource};
use crate::store::{self, IndexedDBStore};
use crate::transaction::IDBTransaction;
use crate::value;
use crate::version_change_event::IDBVersionChangeEvent;
use indexed_db::{FactoryRequestState, IDBDatabaseMetadata};
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{HostValue, JavaScriptHostRuntime};
use std::any::Any;
use std::cmp::Ordering;
use std::rc::Rc;
use webapi_bindings::idl::{IDLException, IDLResult, ScriptException};

const ACCESS_DENIED: &str = "access to the Indexed Database API is denied in this context.";

/// IDBFactory: the Window's `indexedDB`.
pub struct IDBFactory;

impl ScriptNativeObject for IDBFactory {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "IDBFactory"
    }
}

/// GlobalIndexedDB::IdbFactory (global_indexed_db.cc:28-33): the Window's
/// one factory, created on first use.
pub fn FactoryOf<S: IndexedDBStore>(store: &S) -> Rc<IDBFactory> {
    store
        .IndexedDBState()
        .factory
        .borrow_mut()
        .get_or_insert_with(|| Rc::new(IDBFactory))
        .clone()
}

/// IDBFactory::open (idb_factory.cc:258-324).
pub(crate) fn Open<S: IndexedDBStore>(store: &Rc<S>, name: Vec<u16>, version: Option<u64>) -> IDLResult<Rc<IDBRequest>> {
    if version == Some(0) {
        return Err(IDLException::TypeError(
            "Failed to execute 'open' on 'IDBFactory': The version provided must not be 0.".into(),
        ));
    }
    let Some(storage_key) = store.IDBStorageKey() else {
        return Err(IDLException::DOM("SecurityError", ACCESS_DENIED));
    };
    let version = version.map_or(IDBDatabaseMetadata::NO_VERSION, |version| version as i64);
    let request = IDBRequest::Create(
        store,
        RequestSource::None,
        None,
        RequestKind::Open {
            name: name.clone(),
            version,
            delete: false,
        },
    );
    let id = store.IDBBackend().Open(&storage_key, &name, version);
    request.SetFactoryRequestId(id);
    store.IndexedDBState().factory_requests.borrow_mut().push(request.clone());
    // The IDBFactoryClient's first callback arrives as a task.
    PollFactoryRequest(store, &request, 0);
    Ok(request)
}

/// IDBFactory::deleteDatabase (idb_factory.cc:426-505).
pub(crate) fn DeleteDatabase<S: IndexedDBStore>(store: &Rc<S>, name: Vec<u16>) -> IDLResult<Rc<IDBRequest>> {
    let Some(storage_key) = store.IDBStorageKey() else {
        return Err(IDLException::DOM("SecurityError", ACCESS_DENIED));
    };
    let request = IDBRequest::Create(
        store,
        RequestSource::None,
        None,
        RequestKind::Open {
            name: name.clone(),
            version: IDBDatabaseMetadata::DEFAULT_VERSION,
            delete: true,
        },
    );
    let id = store.IDBBackend().DeleteDatabase(&storage_key, &name);
    request.SetFactoryRequestId(id);
    store.IndexedDBState().factory_requests.borrow_mut().push(request.clone());
    PollFactoryRequest(store, &request, 0);
    Ok(request)
}

/// IDBFactory::cmp (idb_factory.cc:507-534).
pub(crate) fn Cmp(runtime: &mut dyn JavaScriptHostRuntime, first: &HostValue, second: &HostValue) -> IDLResult<i16> {
    let first = value::RequireKey(runtime, first)?;
    let second = value::RequireKey(runtime, second)?;
    Ok(match first.Compare(&second) {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    })
}

/// IDBFactory::GetDatabaseInfo (idb_factory.cc:146-219): a promise of the
/// storage key's databases' names and versions, resolved in a task.
pub(crate) fn Databases<S: IndexedDBStore>(store: &Rc<S>, runtime: &mut dyn JavaScriptHostRuntime) -> IDLResult<HostValue> {
    let Some(storage_key) = store.IDBStorageKey() else {
        return Err(IDLException::DOM("SecurityError", "Access to the IndexedDB API is denied in this context."));
    };
    let capability = runtime.NewPromiseCapability().map_err(|exception| {
        IDLException::Script(ScriptException {
            thrown: None,
            exception: Some(exception),
        })
    })?;
    let databases = store.IDBBackend().DatabaseInfo(&storage_key);
    let resolve = capability.resolve.clone();
    store::PostTask(store, 0, move |_, runtime| {
        let list: Vec<HostValue> = databases
            .iter()
            .map(|(name, version)| {
                let name = match String::from_utf16(name) {
                    Ok(name) => HostValue::String(name),
                    Err(_) => HostValue::String16(Rc::from(name.as_slice())),
                };
                HostValue::Record(vec![
                    ("name".into(), name),
                    ("version".into(), HostValue::Number(*version as f64)),
                ])
            })
            .collect();
        let result = runtime.CallValue(
            &HostValue::JavaScriptFunction(resolve),
            &HostValue::default(),
            &[HostValue::Array(list)],
        );
        if let Some(thrown) = result.thrown {
            runtime.ReportException(&thrown);
        }
    });
    Ok(capability.promise)
}

/// Poll open / deleteDatabase request `request` in the backend's
/// connection queue in a task after `delay_ms`.
pub(crate) fn PollFactoryRequest<S: IndexedDBStore>(store: &Rc<S>, request: &Rc<IDBRequest>, delay_ms: u64) {
    let request = request.clone();
    store::PostTask(store, delay_ms, move |store, runtime| {
        Poll(store, runtime, &request);
    });
}

fn RemoveFactoryRequest<S: IndexedDBStore>(store: &S, request: &Rc<IDBRequest>) {
    store
        .IndexedDBState()
        .factory_requests
        .borrow_mut()
        .retain(|other| !Rc::ptr_eq(other, request));
}

/// The IDBFactoryClient callback the backend's state of `request` calls
/// for (IDBOpenDBRequest::OnBlocked / OnUpgradeNeeded / OnOpenDBSuccess /
/// OnDeleteDBSuccess / OnDBFactoryError, idb_open_db_request.cc:151-303).
fn Poll<S: IndexedDBStore>(store: &Rc<S>, runtime: &mut dyn JavaScriptHostRuntime, request: &Rc<IDBRequest>) {
    let Some(id) = request.FactoryRequestId() else {
        return;
    };
    // A request whose final callback was delivered is no longer queued.
    let queued = store
        .IndexedDBState()
        .factory_requests
        .borrow()
        .iter()
        .any(|other| Rc::ptr_eq(other, request));
    if !queued {
        return;
    }
    let backend = store.IDBBackend();
    let mut state = backend.PollFactoryRequest(id);
    if let FactoryRequestState::Pending { blocked: Some(_) } = &state {
        // The connections the version change waits for get their
        // versionchange event first (IndexedDBConnectionCoordinator sends
        // VersionChange before Blocked); this Window's may close in it.
        database::DeliverVersionChanges(store, runtime);
        state = backend.PollFactoryRequest(id);
    }
    let Some(clock) = store.IDBEventClock() else {
        return;
    };
    match state {
        FactoryRequestState::Pending { blocked: None } => PollFactoryRequest(store, request, 4),
        FactoryRequestState::Pending { blocked: Some(blocked) } => {
            // IDBOpenDBRequest::OnBlocked.
            if !request.blocked_fired.replace(true) {
                let event = IDBVersionChangeEvent::Create(
                    "blocked",
                    blocked.old_version.max(0) as u64,
                    blocked.new_version.map(|version| version.max(0) as u64),
                    clock.as_ref(),
                );
                request::DispatchEvent(store, runtime, request, event, "blocked");
            }
            PollFactoryRequest(store, request, 16);
        }
        FactoryRequestState::UpgradeNeeded {
            connection,
            transaction,
            old_version,
            new_version,
            metadata,
        } => {
            // IDBOpenDBRequest::OnUpgradeNeeded (idb_open_db_request.cc
            // 166-218): the connection, its versionchange transaction over
            // the schema as it was, and upgradeneeded.
            let database = IDBDatabase::Create(store, connection, metadata.clone());
            let old_version = old_version.max(IDBDatabaseMetadata::DEFAULT_VERSION);
            let mut old_metadata = metadata;
            old_metadata.version = old_version;
            let transaction = IDBTransaction::CreateVersionChange(store, transaction, &database, request, old_metadata);
            *request.transaction.borrow_mut() = Some(transaction);
            request.SetResult(Some(RequestResult::Database(database)));
            let event = IDBVersionChangeEvent::Create(
                "upgradeneeded",
                old_version as u64,
                Some(new_version.max(1) as u64),
                clock.as_ref(),
            );
            request::DispatchEvent(store, runtime, request, event, "upgradeneeded");
        }
        FactoryRequestState::OpenSuccess { connection, metadata } => {
            RemoveFactoryRequest(&**store, request);
            let database = match request.ResultDatabase() {
                Some(database) if database.connection == connection => database,
                _ => IDBDatabase::Create(store, connection, metadata.clone()),
            };
            database.SetMetadata(metadata);
            // IDBOpenDBRequest::DispatchEventInternal: a connection closed
            // between upgradeneeded and success gets an error instead.
            if database.IsClosePending() {
                request.SetResult(None);
                request::SendError(
                    store,
                    runtime,
                    request,
                    ("AbortError".into(), "The connection was closed.".into()),
                    false,
                );
            } else {
                request::SendResult(store, runtime, request, RequestResult::Database(database));
            }
        }
        FactoryRequestState::DeleteSuccess { old_version } => {
            RemoveFactoryRequest(&**store, request);
            if store.IsContextDestroyed() {
                return;
            }
            request.SetResult(Some(RequestResult::Undefined));
            let event = IDBVersionChangeEvent::Create("success", old_version.max(0) as u64, None, clock.as_ref());
            request::DispatchEvent(store, runtime, request, event, "success");
        }
        FactoryRequestState::Error(error) => {
            RemoveFactoryRequest(&**store, request);
            request::SendError(store, runtime, request, (error.code.Name().to_owned(), error.message), false);
        }
    }
}
