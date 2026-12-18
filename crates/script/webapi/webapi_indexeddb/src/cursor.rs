//! IDBCursor and IDBCursorWithValue (modules/indexeddb/idb_cursor.{h,cc},
//! idb_cursor_with_value.cc at 6c1d401f): openCursor / openKeyCursor,
//! continue / advance / continuePrimaryKey, update and delete.
//!
//! The backend keeps no cursor: each step asks it for the record after the
//! cursor's position (mojom::IDBCursor::Continue / Advance without the
//! prefetch cache).

use crate::index::IDBIndex;
use crate::key_range;
use crate::object_store::{self, IDBObjectStore, StoredValueOf, OBJECT_STORE_DELETED, TRANSACTION_READ_ONLY};
use crate::request::{IDBRequest, RequestResult, RequestSource, StoredValue};
use crate::store::{IndexedDBStore, WrapperValue};
use crate::transaction::{IDBTransaction, Op};
use crate::value;
use indexed_db::{CursorDirection, CursorPosition, IDBKey, IDBKeyRange, IDBRecord, IDBSource, PutMode};
use interaction::script::{ScriptNativeObject, Value};
use javascript::javascript_runtime::{HostValue, JavaScriptHostRuntime};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::rc::{Rc, Weak};
use webapi_bindings::idl::{IDLException, IDLResult};

const SOURCE_DELETED: &str = "The cursor's source or effective object store has been deleted.";
const NO_VALUE: &str = "The cursor is being iterated or has iterated past its end.";

/// IDBCursor::Source.
#[derive(Clone)]
pub enum CursorSource {
    ObjectStore(Rc<IDBObjectStore>),
    Index(Rc<IDBIndex>),
}

/// IDBCursor / IDBCursorWithValue.
pub struct IDBCursor {
    request: Weak<IDBRequest>,
    source: CursorSource,
    direction: CursorDirection,
    key_only: bool,
    range: IDBKeyRange,
    /// The cursor's position and value (key_, primary_key_, value_).
    record: RefCell<Option<IDBRecord>>,
    got_value: Cell<bool>,
    key_value: RefCell<Option<Value>>,
    primary_key_value: RefCell<Option<Value>>,
    value_value: RefCell<Option<Value>>,
}

impl ScriptNativeObject for IDBCursor {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        if self.key_only {
            "IDBCursor"
        } else {
            "IDBCursorWithValue"
        }
    }
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        for slot in [&self.key_value, &self.primary_key_value, &self.value_value] {
            if let Some(value) = slot.borrow().clone() {
                visit(value);
            }
        }
    }
    // IDBCursor::Trace: request_, source_.
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Some(request) = self.request.upgrade() {
            visit(request);
        }
        match &self.source {
            CursorSource::ObjectStore(store) => visit(store.clone()),
            CursorSource::Index(index) => visit(index.clone()),
        }
    }
}

/// openCursor() / openKeyCursor() (IDBObjectStore::openCursor,
/// IDBIndex::openCursor): the request's first result is the cursor at the
/// range's first record in `direction`, or null.
pub(crate) fn OpenCursor<S: IndexedDBStore>(
    store: &Rc<S>,
    runtime: &mut dyn JavaScriptHostRuntime,
    source: CursorSource,
    range: &HostValue,
    direction: CursorDirection,
    key_only: bool,
) -> IDLResult<Rc<IDBRequest>> {
    let (object_store, request_source, deleted, deleted_message) = match &source {
        CursorSource::ObjectStore(object_store) => (
            object_store.clone(),
            RequestSource::ObjectStore(object_store.clone()),
            object_store.IsDeleted(),
            OBJECT_STORE_DELETED,
        ),
        CursorSource::Index(index) => (
            index.object_store.clone(),
            RequestSource::Index(index.clone()),
            index.IsDeleted(),
            crate::index::INDEX_DELETED,
        ),
    };
    if deleted {
        return Err(IDLException::DOM("InvalidStateError", deleted_message));
    }
    let transaction = object_store.transaction.clone();
    if !transaction.IsActive() {
        return Err(transaction.InactiveError());
    }
    let range = key_range::FromScriptValue(&**store, runtime, range)?.unwrap_or_else(IDBKeyRange::Unbounded);
    if !transaction.database.IsConnectionOpen() {
        return Err(IDLException::DOM("InvalidStateError", crate::database::DATABASE_CLOSED));
    }
    let source_ids = SourceIds(&source);
    Ok(object_store::NewRequest(store, &transaction, request_source, |request| {
        let request = Rc::downgrade(request);
        Op(move |backend, transaction| {
            let record = backend.IterateCursor(
                transaction,
                source_ids,
                &range,
                direction,
                &CursorPosition::Start,
                key_only,
            )?;
            Ok(match record {
                None => RequestResult::Null,
                Some(record) => {
                    let cursor = Rc::new(IDBCursor {
                        request,
                        source,
                        direction,
                        key_only,
                        range,
                        record: RefCell::new(None),
                        got_value: Cell::new(false),
                        key_value: RefCell::new(None),
                        primary_key_value: RefCell::new(None),
                        value_value: RefCell::new(None),
                    });
                    RequestResult::CursorRecord(cursor, record)
                }
            })
        })
    }))
}

fn SourceIds(source: &CursorSource) -> IDBSource {
    match source {
        CursorSource::ObjectStore(object_store) => object_store.Source(),
        CursorSource::Index(index) => index.Source(),
    }
}

impl IDBCursor {
    pub(crate) fn EffectiveObjectStore(&self) -> Rc<IDBObjectStore> {
        match &self.source {
            CursorSource::ObjectStore(object_store) => object_store.clone(),
            CursorSource::Index(index) => index.object_store.clone(),
        }
    }
    pub(crate) fn Transaction(&self) -> Rc<IDBTransaction> {
        self.EffectiveObjectStore().transaction.clone()
    }
    pub(crate) fn Request(&self) -> Option<Rc<IDBRequest>> {
        self.request.upgrade()
    }
    pub fn Direction(&self) -> CursorDirection {
        self.direction
    }
    /// IDBCursor::IsDeleted: the source or the effective object store.
    fn IsDeleted(&self) -> bool {
        match &self.source {
            CursorSource::ObjectStore(object_store) => object_store.IsDeleted(),
            CursorSource::Index(index) => index.IsDeleted(),
        }
    }

    /// IDBCursor::SetValueReady (idb_cursor.cc): the cursor's new position,
    /// when the success event is dispatched.
    pub(crate) fn SetValueReady(&self, record: IDBRecord) {
        *self.record.borrow_mut() = Some(record);
        self.got_value.set(true);
        *self.key_value.borrow_mut() = None;
        *self.primary_key_value.borrow_mut() = None;
        *self.value_value.borrow_mut() = None;
    }

    /// IDBCursor::Close: the cursor iterated past its end.
    pub(crate) fn Close(&self) {
        self.got_value.set(false);
    }

    /// IDBCursor::source.
    pub(crate) fn SourceValue<S: IndexedDBStore>(&self, store: &S) -> HostValue {
        match &self.source {
            CursorSource::ObjectStore(object_store) => WrapperValue(store, object_store.clone()),
            CursorSource::Index(index) => WrapperValue(store, index.clone()),
        }
    }

    /// A cached script value of the cursor's record (the
    /// [CachedAttribute] key / primaryKey / value).
    fn Cached<S: IndexedDBStore>(
        self: &Rc<Self>,
        store: &S,
        slot: &RefCell<Option<Value>>,
        make: impl FnOnce(&IDBRecord) -> HostValue,
    ) -> HostValue {
        if let Some(value) = slot.borrow().as_ref() {
            return store.IDBHostValue(value);
        }
        let Some(record) = self.record.borrow().clone() else {
            return HostValue::Undefined(Default::default());
        };
        let value = make(&record);
        if matches!(value, HostValue::JavaScriptValue(_)) {
            let kept = store.IDBScriptValue(value);
            *slot.borrow_mut() = Some(kept.clone());
            store.Trace(self.clone());
            return store.IDBHostValue(&kept);
        }
        value
    }

    /// IDBCursor::key.
    pub(crate) fn KeyValue<S: IndexedDBStore>(self: &Rc<Self>, store: &S, runtime: &mut dyn JavaScriptHostRuntime) -> HostValue {
        self.Cached(store, &self.key_value, |record| value::KeyToValue(runtime, &record.key))
    }
    /// IDBCursor::primaryKey.
    pub(crate) fn PrimaryKeyValue<S: IndexedDBStore>(
        self: &Rc<Self>,
        store: &S,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostValue {
        self.Cached(store, &self.primary_key_value, |record| value::KeyToValue(runtime, &record.primary_key))
    }
    /// IDBCursorWithValue::value.
    pub(crate) fn Value<S: IndexedDBStore>(self: &Rc<Self>, store: &S, runtime: &mut dyn JavaScriptHostRuntime) -> HostValue {
        let inject = self.EffectiveObjectStore().InjectPath();
        self.Cached(store, &self.value_value, |record| {
            StoredValueOf(record, &inject).map_or(HostValue::Undefined(Default::default()), |stored: StoredValue| {
                stored.ToValue(runtime)
            })
        })
    }

    /// The common preconditions of continue / advance / update / delete.
    fn CheckIterable(&self) -> IDLResult<Rc<IDBTransaction>> {
        let transaction = self.Transaction();
        if !transaction.IsActive() {
            return Err(transaction.InactiveError());
        }
        if self.IsDeleted() {
            return Err(IDLException::DOM("InvalidStateError", SOURCE_DELETED));
        }
        if !self.got_value.get() {
            return Err(IDLException::DOM("InvalidStateError", NO_VALUE));
        }
        Ok(transaction)
    }

    /// Move the cursor: its request waits for the record `position`
    /// reaches (IDBCursor::Continue / Advance over mojom::IDBCursor).
    fn Iterate<S: IndexedDBStore>(self: &Rc<Self>, store: &Rc<S>, position: CursorPosition) -> IDLResult<()> {
        let transaction = self.Transaction();
        let Some(request) = self.Request() else {
            return Err(IDLException::DOM("InvalidStateError", NO_VALUE));
        };
        self.got_value.set(false);
        request.SetPendingCursor(&**store, self);
        let cursor = self.clone();
        let source = SourceIds(&self.source);
        let range = self.range.clone();
        let direction = self.direction;
        let key_only = self.key_only;
        IDBTransaction::Schedule(
            store,
            &transaction,
            &request,
            Op(move |backend, transaction| {
                let record = backend.IterateCursor(transaction, source, &range, direction, &position, key_only)?;
                Ok(match record {
                    None => RequestResult::Null,
                    Some(record) => RequestResult::CursorRecord(cursor, record),
                })
            }),
        );
        Ok(())
    }

    fn Position(&self) -> Option<(IDBKey, IDBKey)> {
        self.record
            .borrow()
            .as_ref()
            .map(|record| (record.key.clone(), record.primary_key.clone()))
    }

    /// IDBCursor::Continue (idb_cursor.cc): to the next record, or the first
    /// one at or past `key` in the cursor's direction.
    pub(crate) fn Continue<S: IndexedDBStore>(
        self: &Rc<Self>,
        store: &Rc<S>,
        runtime: &mut dyn JavaScriptHostRuntime,
        key: &HostValue,
    ) -> IDLResult<()> {
        let target = if matches!(key, HostValue::Undefined(_) | HostValue::Null(_)) {
            None
        } else {
            Some(value::RequireKey(runtime, key)?)
        };
        self.CheckIterable()?;
        let Some((current_key, current_primary_key)) = self.Position() else {
            return Err(IDLException::DOM("InvalidStateError", NO_VALUE));
        };
        if let Some(target) = &target {
            let order = target.Compare(&current_key);
            if self.direction.IsForward() && order != Ordering::Greater {
                return Err(IDLException::DOM(
                    "DataError",
                    "The parameter is less than or equal to this cursor's position.",
                ));
            }
            if !self.direction.IsForward() && order != Ordering::Less {
                return Err(IDLException::DOM(
                    "DataError",
                    "The parameter is greater than or equal to this cursor's position.",
                ));
            }
        }
        self.Iterate(
            store,
            CursorPosition::After {
                current_key,
                current_primary_key,
                target,
                target_primary_key: None,
                count: 1,
            },
        )
    }

    /// IDBCursor::continuePrimaryKey (idb_cursor.cc).
    pub(crate) fn ContinuePrimaryKey<S: IndexedDBStore>(
        self: &Rc<Self>,
        store: &Rc<S>,
        runtime: &mut dyn JavaScriptHostRuntime,
        key: &HostValue,
        primary_key: &HostValue,
    ) -> IDLResult<()> {
        let key = value::RequireKey(runtime, key)?;
        let primary_key = value::RequireKey(runtime, primary_key)?;
        let transaction = self.Transaction();
        if !transaction.IsActive() {
            return Err(transaction.InactiveError());
        }
        if self.IsDeleted() {
            return Err(IDLException::DOM("InvalidStateError", SOURCE_DELETED));
        }
        if !matches!(self.source, CursorSource::Index(_)) {
            return Err(IDLException::DOM("InvalidAccessError", "The cursor's source is not an index."));
        }
        if self.direction.IsUnique() {
            return Err(IDLException::DOM(
                "InvalidAccessError",
                "The cursor's direction is not 'next' or 'prev'.",
            ));
        }
        if !self.got_value.get() {
            return Err(IDLException::DOM("InvalidStateError", NO_VALUE));
        }
        let Some((current_key, current_primary_key)) = self.Position() else {
            return Err(IDLException::DOM("InvalidStateError", NO_VALUE));
        };
        let order = key
            .Compare(&current_key)
            .then_with(|| primary_key.Compare(&current_primary_key));
        if self.direction.IsForward() && order != Ordering::Greater {
            return Err(IDLException::DOM(
                "DataError",
                "The parameter is less than or equal to this cursor's position.",
            ));
        }
        if !self.direction.IsForward() && order != Ordering::Less {
            return Err(IDLException::DOM(
                "DataError",
                "The parameter is greater than or equal to this cursor's position.",
            ));
        }
        self.Iterate(
            store,
            CursorPosition::After {
                current_key,
                current_primary_key,
                target: Some(key),
                target_primary_key: Some(primary_key),
                count: 1,
            },
        )
    }

    /// IDBCursor::advance (idb_cursor.cc).
    pub(crate) fn Advance<S: IndexedDBStore>(self: &Rc<Self>, store: &Rc<S>, count: u32) -> IDLResult<()> {
        if count == 0 {
            return Err(IDLException::TypeError(
                "Failed to execute 'advance' on 'IDBCursor': A count argument with value 0 (zero) was supplied, must be greater than 0.".into(),
            ));
        }
        self.CheckIterable()?;
        let Some((current_key, current_primary_key)) = self.Position() else {
            return Err(IDLException::DOM("InvalidStateError", NO_VALUE));
        };
        self.Iterate(
            store,
            CursorPosition::After {
                current_key,
                current_primary_key,
                target: None,
                target_primary_key: None,
                count,
            },
        )
    }

    /// IDBCursor::update (idb_cursor.cc): put `value` at the cursor's
    /// primary key in the effective object store.
    pub(crate) fn Update<S: IndexedDBStore>(
        self: &Rc<Self>,
        store: &Rc<S>,
        runtime: &mut dyn JavaScriptHostRuntime,
        value: &HostValue,
    ) -> IDLResult<Rc<IDBRequest>> {
        let transaction = self.Transaction();
        if !transaction.IsActive() {
            return Err(transaction.InactiveError());
        }
        if transaction.IsReadOnly() {
            return Err(IDLException::DOM("ReadOnlyError", TRANSACTION_READ_ONLY));
        }
        if self.IsDeleted() {
            return Err(IDLException::DOM("InvalidStateError", SOURCE_DELETED));
        }
        if !self.got_value.get() {
            return Err(IDLException::DOM("InvalidStateError", NO_VALUE));
        }
        if self.key_only {
            return Err(IDLException::DOM("InvalidStateError", "The cursor is a key cursor."));
        }
        let primary_key = self.Position().map(|(_, primary_key)| primary_key);
        object_store::DoPut(
            store,
            runtime,
            &self.EffectiveObjectStore(),
            PutMode::CursorUpdate,
            RequestSource::Cursor(self.clone()),
            value,
            Some(primary_key),
        )
    }

    /// IDBCursor::Delete (idb_cursor.cc).
    pub(crate) fn Delete<S: IndexedDBStore>(self: &Rc<Self>, store: &Rc<S>) -> IDLResult<Rc<IDBRequest>> {
        let transaction = self.Transaction();
        if !transaction.IsActive() {
            return Err(transaction.InactiveError());
        }
        if transaction.IsReadOnly() {
            return Err(IDLException::DOM("ReadOnlyError", TRANSACTION_READ_ONLY));
        }
        if self.IsDeleted() {
            return Err(IDLException::DOM("InvalidStateError", SOURCE_DELETED));
        }
        if !self.got_value.get() {
            return Err(IDLException::DOM("InvalidStateError", NO_VALUE));
        }
        if self.key_only {
            return Err(IDLException::DOM("InvalidStateError", "The cursor is a key cursor."));
        }
        let Some((_, primary_key)) = self.Position() else {
            return Err(IDLException::DOM("InvalidStateError", NO_VALUE));
        };
        object_store::DeleteRange(
            store,
            &self.EffectiveObjectStore(),
            RequestSource::Cursor(self.clone()),
            IDBKeyRange::Only(primary_key),
        )
    }
}
