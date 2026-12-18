//! IDBObjectStore (modules/indexeddb/idb_object_store.{h,cc} at 6c1d401f):
//! put / add with key paths, key generators and index keys, the reads,
//! delete / clear, cursors, and the versionchange schema operations
//! (createIndex with its IndexPopulator, deleteIndex, rename).

use crate::database::{DATABASE_CLOSED, NOT_VERSION_CHANGE};
use crate::dom_string_list::DOMStringList;
use crate::index::IDBIndex;
use crate::key_range;
use crate::request::{IDBRequest, RequestKind, RequestResult, RequestSource, StoredValue};
use crate::store::IndexedDBStore;
use crate::transaction::{IDBTransaction, Op, Operation};
use crate::value::{self, KeyPathKey};
use indexed_db::{
    CursorDirection, IDBDatabaseMetadata, IDBIndexKeys, IDBIndexMetadata, IDBKey, IDBKeyPath,
    IDBKeyRange, IDBObjectStoreMetadata, IDBRecord, IDBSource, IDBValue, PutMode,
};
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{HostValue, JavaScriptHostRuntime};
use javascript::serialized_script_value::structured_value as structured;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use webapi_bindings::idl::{IDLException, IDLResult};

pub const OBJECT_STORE_DELETED: &str = "The object store has been deleted.";
pub const TRANSACTION_READ_ONLY: &str = "The transaction is read-only.";

/// IDBObjectStore: one object store as one transaction sees it.
pub struct IDBObjectStore {
    pub(crate) id: i64,
    pub(crate) transaction: Rc<IDBTransaction>,
    name: RefCell<Vec<u16>>,
    deleted: Cell<bool>,
    /// index_map_.
    indexes: RefCell<Vec<Rc<IDBIndex>>>,
}

impl ScriptNativeObject for IDBObjectStore {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "IDBObjectStore"
    }
    // IDBObjectStore::Trace: transaction_, index_map_.
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        visit(self.transaction.clone());
        for index in self.indexes.borrow().iter() {
            visit(index.clone());
        }
    }
}

/// A new request of `transaction` whose backend operation `build` makes
/// (it may name the request: a cursor's).
pub(crate) fn NewRequest<S: IndexedDBStore>(
    store: &Rc<S>,
    transaction: &Rc<IDBTransaction>,
    source: RequestSource,
    build: impl FnOnce(&Rc<IDBRequest>) -> Operation,
) -> Rc<IDBRequest> {
    let request = IDBRequest::Create(store, source, Some(transaction), RequestKind::Normal);
    let operation = build(&request);
    IDBTransaction::Schedule(store, transaction, &request, operation);
    request
}

/// The stored value of a record a read returns.
pub(crate) fn StoredValueOf(record: &IDBRecord, inject: &Option<Vec<u16>>) -> Option<StoredValue> {
    record.value.as_ref().map(|value| StoredValue {
        bytes: value.bytes.clone(),
        primary_key: record.primary_key.clone(),
        inject: inject.clone(),
    })
}

impl IDBObjectStore {
    pub(crate) fn new(id: i64, name: Vec<u16>, transaction: Rc<IDBTransaction>) -> Rc<Self> {
        Rc::new(Self {
            id,
            transaction,
            name: RefCell::new(name),
            deleted: Cell::new(false),
            indexes: RefCell::new(Vec::new()),
        })
    }

    /// The store's metadata in its connection's schema.
    pub fn Metadata(&self) -> Option<IDBObjectStoreMetadata> {
        self.transaction.database.Metadata().object_stores.get(&self.id).cloned()
    }

    /// IDBObjectStore::IsDeleted.
    pub fn IsDeleted(&self) -> bool {
        self.deleted.get()
            || !self
                .transaction
                .database
                .Metadata()
                .object_stores
                .contains_key(&self.id)
    }
    pub(crate) fn MarkDeleted(&self) {
        self.deleted.set(true);
        for index in self.indexes.borrow().iter() {
            index.MarkDeleted();
        }
    }
    /// IDBObjectStore::RevertMetadata: an aborted versionchange restores
    /// the store as it was.
    pub(crate) fn RevertDeleted(&self, old: &IDBDatabaseMetadata) {
        let Some(metadata) = old.object_stores.get(&self.id) else {
            return;
        };
        self.deleted.set(false);
        *self.name.borrow_mut() = metadata.name.clone();
        for index in self.indexes.borrow().iter() {
            if metadata.indexes.contains_key(&index.id) {
                index.RevertDeleted(metadata);
            } else {
                index.MarkDeleted();
            }
        }
    }
    pub(crate) fn ClearIndexCache(&self) {
        self.indexes.borrow_mut().clear();
    }
    pub fn Name(&self) -> Vec<u16> {
        self.name.borrow().clone()
    }
    pub(crate) fn Source(&self) -> IDBSource {
        IDBSource {
            object_store_id: self.id,
            index_id: None,
        }
    }
    /// The key path a generated primary key is injected at when a value is
    /// read (IDBValue::SetInjectedPrimaryKey: auto-increment stores with
    /// an inline key path).
    pub(crate) fn InjectPath(&self) -> Option<Vec<u16>> {
        let metadata = self.Metadata()?;
        match metadata.key_path {
            IDBKeyPath::String(path) if metadata.auto_increment && !path.is_empty() => Some(path),
            _ => None,
        }
    }

    /// The read preconditions (deleted, then inactive).
    fn CheckRead(&self) -> IDLResult<()> {
        if self.IsDeleted() {
            return Err(IDLException::DOM("InvalidStateError", OBJECT_STORE_DELETED));
        }
        if !self.transaction.IsActive() {
            return Err(self.transaction.InactiveError());
        }
        Ok(())
    }
    /// The write preconditions (deleted, inactive, read-only).
    fn CheckWrite(&self) -> IDLResult<()> {
        self.CheckRead()?;
        if self.transaction.IsReadOnly() {
            return Err(IDLException::DOM("ReadOnlyError", TRANSACTION_READ_ONLY));
        }
        Ok(())
    }
    fn CheckOpen(&self) -> IDLResult<()> {
        if !self.transaction.database.IsConnectionOpen() {
            return Err(IDLException::DOM("InvalidStateError", DATABASE_CLOSED));
        }
        Ok(())
    }

    /// IDBObjectStore::indexNames.
    pub(crate) fn IndexNames(&self) -> Rc<DOMStringList> {
        let mut names: Vec<Vec<u16>> = self
            .Metadata()
            .map(|metadata| metadata.indexes.values().map(|index| index.name.clone()).collect())
            .unwrap_or_default();
        names.sort();
        DOMStringList::new(names)
    }

    /// IDBObjectStore::setName (idb_object_store.cc).
    pub(crate) fn SetName<S: IndexedDBStore>(&self, store: &Rc<S>, name: Vec<u16>) -> IDLResult<()> {
        if !self.transaction.IsVersionChange() {
            return Err(IDLException::DOM("InvalidStateError", NOT_VERSION_CHANGE));
        }
        if !self.transaction.IsActive() {
            return Err(self.transaction.InactiveError());
        }
        if self.IsDeleted() {
            return Err(IDLException::DOM("InvalidStateError", OBJECT_STORE_DELETED));
        }
        if *self.name.borrow() == name {
            return Ok(());
        }
        if self.transaction.database.Metadata().FindObjectStoreId(&name).is_some() {
            return Err(IDLException::DOM(
                "ConstraintError",
                "An object store with the specified name already exists.",
            ));
        }
        self.CheckOpen()?;
        let _ = store.IDBBackend().RenameObjectStore(self.transaction.id, self.id, &name);
        if let Some(metadata) = self.transaction.database.MetadataMut().object_stores.get_mut(&self.id) {
            metadata.name = name.clone();
        }
        *self.name.borrow_mut() = name;
        Ok(())
    }

    /// IDBObjectStore::index (idb_object_store.cc:856-892).
    pub(crate) fn Index(self: &Rc<Self>, name: &[u16]) -> IDLResult<Rc<IDBIndex>> {
        if self.IsDeleted() {
            return Err(IDLException::DOM("InvalidStateError", OBJECT_STORE_DELETED));
        }
        if self.transaction.IsFinished() || self.transaction.IsFinishing() {
            return Err(IDLException::DOM("InvalidStateError", "The transaction has finished."));
        }
        if let Some(index) = self
            .indexes
            .borrow()
            .iter()
            .find(|index| !index.IsDeleted() && index.Name() == name)
        {
            return Ok(index.clone());
        }
        let Some(id) = self.Metadata().and_then(|metadata| metadata.FindIndexId(name)) else {
            return Err(IDLException::DOM("NotFoundError", "The specified index was not found."));
        };
        let index = IDBIndex::new(id, name.to_vec(), self.clone());
        self.indexes.borrow_mut().push(index.clone());
        Ok(index)
    }

    /// IDBObjectStore::createIndex (idb_object_store.cc:773-854), with the
    /// IndexPopulator that sets the new index's keys of the existing
    /// records (a request that does not propagate; a uniqueness violation
    /// aborts the transaction with its ConstraintError).
    pub(crate) fn CreateIndex<S: IndexedDBStore>(
        self: &Rc<Self>,
        store: &Rc<S>,
        name: Vec<u16>,
        key_path: IDBKeyPath,
        unique: bool,
        multi_entry: bool,
    ) -> IDLResult<Rc<IDBIndex>> {
        if !self.transaction.IsVersionChange() {
            return Err(IDLException::DOM("InvalidStateError", NOT_VERSION_CHANGE));
        }
        if self.IsDeleted() {
            return Err(IDLException::DOM("InvalidStateError", OBJECT_STORE_DELETED));
        }
        if !self.transaction.IsActive() {
            return Err(self.transaction.InactiveError());
        }
        let Some(metadata) = self.Metadata() else {
            return Err(IDLException::DOM("InvalidStateError", OBJECT_STORE_DELETED));
        };
        if metadata.FindIndexId(&name).is_some() {
            return Err(IDLException::DOM("ConstraintError", "An index with the specified name already exists."));
        }
        if !key_path.IsValid() {
            return Err(IDLException::DOM("SyntaxError", "The keyPath argument contains an invalid key path."));
        }
        if matches!(key_path, IDBKeyPath::Array(_)) && multi_entry {
            return Err(IDLException::DOM(
                "InvalidAccessError",
                "The keyPath argument was an array and the multiEntry option is true.",
            ));
        }
        self.CheckOpen()?;
        let index_id = metadata.max_index_id + 1;
        let index_metadata = IDBIndexMetadata {
            id: index_id,
            name: name.clone(),
            key_path,
            unique,
            multi_entry,
        };
        let backend = store.IDBBackend();
        backend
            .CreateIndex(self.transaction.id, self.id, index_metadata.clone())
            .map_err(|error| IDLException::DOM("UnknownError", error.message))?;
        if let Some(schema) = self.transaction.database.MetadataMut().object_stores.get_mut(&self.id) {
            schema.max_index_id = index_id;
            schema.indexes.insert(index_id, index_metadata.clone());
        }
        let index = IDBIndex::new(index_id, name, self.clone());
        self.indexes.borrow_mut().push(index.clone());
        // IndexPopulator over a cursor of every record.
        let object_store_id = self.id;
        let inject = self.InjectPath();
        let request = NewRequest(store, &self.transaction, RequestSource::ObjectStore(self.clone()), |_| {
            Op(move |backend, transaction| {
                for record in backend.AllRecords(transaction, object_store_id)? {
                    let Some(value) = record.value else {
                        continue;
                    };
                    let Some(mut tree) = structured::ParseBytes(&value.bytes) else {
                        continue;
                    };
                    if let Some(path) = &inject {
                        value::InjectKey(&mut tree, path, &record.primary_key);
                    }
                    let keys = value::IndexKeysForValue(&tree, &index_metadata);
                    backend.SetIndexKeys(
                        transaction,
                        object_store_id,
                        record.primary_key,
                        IDBIndexKeys {
                            index_id,
                            keys,
                        },
                    )?;
                }
                Ok(RequestResult::Undefined)
            })
        });
        request.PreventPropagation();
        Ok(index)
    }

    /// IDBObjectStore::deleteIndex (idb_object_store.cc:894-940).
    pub(crate) fn DeleteIndex<S: IndexedDBStore>(&self, store: &Rc<S>, name: &[u16]) -> IDLResult<()> {
        if !self.transaction.IsVersionChange() {
            return Err(IDLException::DOM("InvalidStateError", NOT_VERSION_CHANGE));
        }
        if self.IsDeleted() {
            return Err(IDLException::DOM("InvalidStateError", OBJECT_STORE_DELETED));
        }
        if !self.transaction.IsActive() {
            return Err(self.transaction.InactiveError());
        }
        let Some(index_id) = self.Metadata().and_then(|metadata| metadata.FindIndexId(name)) else {
            return Err(IDLException::DOM("NotFoundError", "The specified index was not found."));
        };
        self.CheckOpen()?;
        let _ = store.IDBBackend().DeleteIndex(self.transaction.id, self.id, index_id);
        if let Some(schema) = self.transaction.database.MetadataMut().object_stores.get_mut(&self.id) {
            schema.indexes.remove(&index_id);
        }
        for index in self.indexes.borrow().iter() {
            if index.id == index_id {
                index.MarkDeleted();
            }
        }
        Ok(())
    }
}

/// IDBObjectStore::DoPut (idb_object_store.cc:360-578). `key` is the key
/// argument (None: not given; Some(None): not a valid key) or, for a
/// cursor update, the cursor's primary key.
pub(crate) fn DoPut<S: IndexedDBStore>(
    store: &Rc<S>,
    runtime: &mut dyn JavaScriptHostRuntime,
    object_store: &Rc<IDBObjectStore>,
    mode: PutMode,
    source: RequestSource,
    value: &HostValue,
    key: Option<Option<IDBKey>>,
) -> IDLResult<Rc<IDBRequest>> {
    object_store.CheckWrite()?;
    let transaction = object_store.transaction.clone();
    // SetActiveDuringSerialization: the transaction is inactive while the
    // value's getters run.
    transaction.state.set(crate::transaction::TransactionState::Inactive);
    let serialized = value::Serialize(runtime, value);
    if transaction.state.get() == crate::transaction::TransactionState::Inactive {
        transaction.state.set(crate::transaction::TransactionState::Active);
    }
    let serialized = serialized?;
    let Some(metadata) = object_store.Metadata() else {
        return Err(IDLException::DOM("InvalidStateError", OBJECT_STORE_DELETED));
    };
    let uses_in_line_keys = !metadata.key_path.IsNull();
    let has_key_generator = metadata.auto_increment;
    if mode != PutMode::CursorUpdate && uses_in_line_keys && key.is_some() {
        return Err(IDLException::DOM(
            "DataError",
            "The object store uses in-line keys and the key parameter was provided.",
        ));
    }
    // The clone keys are read from.
    let tree = structured::Parse(&serialized);
    let mut key = key;
    if mode == PutMode::CursorUpdate && uses_in_line_keys {
        let effective = key.clone().flatten();
        let path_key = tree.as_ref().map(|tree| value::EvaluateKeyPath(tree, &metadata.key_path));
        let matches = match (&path_key, &effective) {
            (Some(KeyPathKey::Key(path_key)), Some(effective)) => path_key.IsEqual(effective),
            _ => false,
        };
        if !matches {
            return Err(IDLException::DOM(
                "DataError",
                "The effective object store of this cursor uses in-line keys and evaluating the key path of the value parameter results in a different value than the cursor's effective key.",
            ));
        }
    }
    if !uses_in_line_keys && !has_key_generator && key.is_none() {
        return Err(IDLException::DOM(
            "DataError",
            "The object store uses out-of-line keys and has no key generator and the key parameter was not provided.",
        ));
    }
    if uses_in_line_keys && mode != PutMode::CursorUpdate {
        let path_key = tree
            .as_ref()
            .map_or(KeyPathKey::Missing, |tree| value::EvaluateKeyPath(tree, &metadata.key_path));
        match path_key {
            KeyPathKey::Key(path_key) => key = Some(Some(path_key)),
            KeyPathKey::Invalid => {
                return Err(IDLException::DOM(
                    "DataError",
                    "Evaluating the object store's key path yielded a value that is not a valid key.",
                ))
            }
            KeyPathKey::Missing => {
                if !has_key_generator {
                    return Err(IDLException::DOM(
                        "DataError",
                        "Evaluating the object store's key path did not yield a value.",
                    ));
                }
                let injectable = match (&tree, &metadata.key_path) {
                    (Some(tree), IDBKeyPath::String(path)) => value::CanInjectKey(tree, path),
                    _ => false,
                };
                if !injectable {
                    return Err(IDLException::DOM("DataError", "A generated key could not be inserted into the value."));
                }
            }
        }
    }
    let key = match key {
        None => None,
        Some(None) => return Err(IDLException::DOM("DataError", "The parameter is not a valid key.")),
        Some(Some(key)) => Some(key),
    };
    object_store.CheckOpen()?;
    let index_keys: Vec<IDBIndexKeys> = metadata
        .indexes
        .values()
        .map(|index| IDBIndexKeys {
            index_id: index.id,
            keys: tree
                .as_ref()
                .map(|tree| value::IndexKeysForValue(tree, index))
                .unwrap_or_default(),
        })
        .collect();
    let object_store_id = object_store.id;
    let stored = IDBValue {
        bytes: serialized.StorageBytes(),
    };
    Ok(NewRequest(store, &transaction, source, |_| {
        Op(move |backend, transaction| {
            backend
                .Put(transaction, object_store_id, stored, key, mode, index_keys)
                .map(RequestResult::Key)
        })
    }))
}

/// get() / getKey() (IDBObjectStore::get / getKey, IDBIndex::get / getKey):
/// the first record of the range, or its primary key.
#[allow(clippy::too_many_arguments)]
pub(crate) fn Get<S: IndexedDBStore>(
    store: &Rc<S>,
    runtime: &mut dyn JavaScriptHostRuntime,
    transaction: &Rc<IDBTransaction>,
    source: RequestSource,
    source_ids: IDBSource,
    inject: Option<Vec<u16>>,
    key: &HostValue,
    key_only: bool,
) -> IDLResult<Rc<IDBRequest>> {
    let range = key_range::RequiredRange(&**store, runtime, key)?;
    if !transaction.database.IsConnectionOpen() {
        return Err(IDLException::DOM("InvalidStateError", DATABASE_CLOSED));
    }
    Ok(NewRequest(store, transaction, source, |_| {
        Op(move |backend, transaction| {
            let record = backend.Get(transaction, source_ids, &range, key_only)?;
            Ok(match record {
                None => RequestResult::Undefined,
                Some(record) if key_only => RequestResult::Key(record.primary_key),
                Some(record) => match StoredValueOf(&record, &inject) {
                    Some(stored) => RequestResult::Value(stored),
                    None => RequestResult::Undefined,
                },
            })
        })
    }))
}

/// getAll() / getAllKeys() (IDBObjectStore::CreateGetAllRequest,
/// idb_object_store.cc:1175-1260): up to `count` records of the range.
#[allow(clippy::too_many_arguments)]
pub(crate) fn GetAll<S: IndexedDBStore>(
    store: &Rc<S>,
    runtime: &mut dyn JavaScriptHostRuntime,
    transaction: &Rc<IDBTransaction>,
    source: RequestSource,
    source_ids: IDBSource,
    inject: Option<Vec<u16>>,
    query: &HostValue,
    count: Option<u32>,
    keys_only: bool,
) -> IDLResult<Rc<IDBRequest>> {
    let range = key_range::FromScriptValue(&**store, runtime, query)?.unwrap_or_else(IDBKeyRange::Unbounded);
    if !transaction.database.IsConnectionOpen() {
        return Err(IDLException::DOM("InvalidStateError", DATABASE_CLOSED));
    }
    let max_count = count.unwrap_or(0);
    Ok(NewRequest(store, transaction, source, |_| {
        Op(move |backend, transaction| {
            let records = backend.GetAll(
                transaction,
                source_ids,
                &range,
                max_count,
                CursorDirection::Next,
                keys_only,
            )?;
            Ok(if keys_only {
                RequestResult::Keys(records.into_iter().map(|record| record.primary_key).collect())
            } else {
                RequestResult::Values(
                    records
                        .iter()
                        .filter_map(|record| StoredValueOf(record, &inject))
                        .collect(),
                )
            })
        })
    }))
}

/// count() (IDBObjectStore::count, IDBIndex::count).
pub(crate) fn Count<S: IndexedDBStore>(
    store: &Rc<S>,
    runtime: &mut dyn JavaScriptHostRuntime,
    transaction: &Rc<IDBTransaction>,
    source: RequestSource,
    source_ids: IDBSource,
    key: &HostValue,
) -> IDLResult<Rc<IDBRequest>> {
    let range = key_range::FromScriptValue(&**store, runtime, key)?.unwrap_or_else(IDBKeyRange::Unbounded);
    if !transaction.database.IsConnectionOpen() {
        return Err(IDLException::DOM("InvalidStateError", DATABASE_CLOSED));
    }
    Ok(NewRequest(store, transaction, source, |_| {
        Op(move |backend, transaction| {
            backend
                .Count(transaction, source_ids, &range)
                .map(|count| RequestResult::Number(count as f64))
        })
    }))
}

/// IDBObjectStore::Delete (idb_object_store.cc:580-640) of a range; the
/// cursor's delete() names the cursor as the source.
pub(crate) fn DeleteRange<S: IndexedDBStore>(
    store: &Rc<S>,
    object_store: &Rc<IDBObjectStore>,
    source: RequestSource,
    range: IDBKeyRange,
) -> IDLResult<Rc<IDBRequest>> {
    object_store.CheckOpen()?;
    let object_store_id = object_store.id;
    Ok(NewRequest(store, &object_store.transaction, source, |_| {
        Op(move |backend, transaction| {
            backend
                .DeleteRange(transaction, object_store_id, &range)
                .map(|()| RequestResult::Undefined)
        })
    }))
}

impl IDBObjectStore {
    pub(crate) fn Put<S: IndexedDBStore>(
        self: &Rc<Self>,
        store: &Rc<S>,
        runtime: &mut dyn JavaScriptHostRuntime,
        value: &HostValue,
        key: Option<HostValue>,
        mode: PutMode,
    ) -> IDLResult<Rc<IDBRequest>> {
        // An undefined key is no key (IDBObjectStore::DoPut,
        // idb_object_store.cc:365-371).
        let key = match key {
            None | Some(HostValue::Undefined(_)) => None,
            Some(key) => Some(value::ValueToKey(runtime, &key)?),
        };
        DoPut(store, runtime, self, mode, RequestSource::ObjectStore(self.clone()), value, key)
    }

    pub(crate) fn Get<S: IndexedDBStore>(
        self: &Rc<Self>,
        store: &Rc<S>,
        runtime: &mut dyn JavaScriptHostRuntime,
        key: &HostValue,
        key_only: bool,
    ) -> IDLResult<Rc<IDBRequest>> {
        self.CheckRead()?;
        Get(
            store,
            runtime,
            &self.transaction,
            RequestSource::ObjectStore(self.clone()),
            self.Source(),
            self.InjectPath(),
            key,
            key_only,
        )
    }

    pub(crate) fn GetAll<S: IndexedDBStore>(
        self: &Rc<Self>,
        store: &Rc<S>,
        runtime: &mut dyn JavaScriptHostRuntime,
        query: &HostValue,
        count: Option<u32>,
        keys_only: bool,
    ) -> IDLResult<Rc<IDBRequest>> {
        self.CheckRead()?;
        GetAll(
            store,
            runtime,
            &self.transaction,
            RequestSource::ObjectStore(self.clone()),
            self.Source(),
            self.InjectPath(),
            query,
            count,
            keys_only,
        )
    }

    pub(crate) fn Count<S: IndexedDBStore>(
        self: &Rc<Self>,
        store: &Rc<S>,
        runtime: &mut dyn JavaScriptHostRuntime,
        key: &HostValue,
    ) -> IDLResult<Rc<IDBRequest>> {
        self.CheckRead()?;
        Count(store, runtime, &self.transaction, RequestSource::ObjectStore(self.clone()), self.Source(), key)
    }

    pub(crate) fn Delete<S: IndexedDBStore>(
        self: &Rc<Self>,
        store: &Rc<S>,
        runtime: &mut dyn JavaScriptHostRuntime,
        key: &HostValue,
    ) -> IDLResult<Rc<IDBRequest>> {
        self.CheckWrite()?;
        let range = key_range::RequiredRange(&**store, runtime, key)?;
        DeleteRange(store, self, RequestSource::ObjectStore(self.clone()), range)
    }

    /// IDBObjectStore::clear (idb_object_store.cc).
    pub(crate) fn Clear<S: IndexedDBStore>(self: &Rc<Self>, store: &Rc<S>) -> IDLResult<Rc<IDBRequest>> {
        self.CheckWrite()?;
        self.CheckOpen()?;
        let object_store_id = self.id;
        Ok(NewRequest(store, &self.transaction, RequestSource::ObjectStore(self.clone()), |_| {
            Op(move |backend, transaction| {
                backend
                    .Clear(transaction, object_store_id)
                    .map(|()| RequestResult::Undefined)
            })
        }))
    }
}
