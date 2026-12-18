//! The generated IndexedDB members (`idl`'s `<Name>Impl` traits) over the
//! Window store's natives, and their routing: the receiver checks (Blink's
//! WrapperTypeInfo checks of the generated callbacks) and the continuation
//! a member call runs in with the realm runtime.

use crate::cursor::{self, CursorSource, IDBCursor};
use crate::database::IDBDatabase;
use crate::dom_string_list::DOMStringList;
use crate::factory::{self, IDBFactory};
use crate::idl;
use crate::index::IDBIndex;
use crate::key_range::{self, KeyRange};
use crate::object_store::IDBObjectStore;
use crate::request::IDBRequest;
use crate::store::{self, IndexedDBStore, Native};
use crate::transaction::IDBTransaction;
use crate::value;
use crate::version_change_event::IDBVersionChangeEvent;
use indexed_db::{CursorDirection, Durability, PutMode, TransactionMode};
use interaction::events::{EventInit, EventRef};
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{
    HostCall, HostContinuation, HostObjectRef, HostResult, HostValue, JavaScriptExceptionKind,
    JavaScriptHostRuntime,
};
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};
use webapi_bindings::wrapper_store::GeneratedCall;

/// The interfaces of this area.
pub const INDEXEDDB_INTERFACES: &[&str] = &[
    "IDBFactory",
    "IDBRequest",
    "IDBOpenDBRequest",
    "IDBDatabase",
    "IDBTransaction",
    "IDBObjectStore",
    "IDBIndex",
    "IDBCursor",
    "IDBCursorWithValue",
    "IDBKeyRange",
    "IDBVersionChangeEvent",
    "DOMStringList",
];

fn Illegal() -> IDLException {
    IDLException::TypeError("Illegal invocation".into())
}

/// The receiver of one generated member: wrapper `receiver` of the Window
/// store (0 for a constructor or static operation) with the call's realm
/// runtime ([CallWith=ScriptState]).
pub struct IndexedDBBinding<'a, S: IndexedDBStore> {
    pub store: &'a Rc<S>,
    pub runtime: RefCell<&'a mut dyn JavaScriptHostRuntime>,
    pub receiver: u64,
}

impl<S: IndexedDBStore> IndexedDBBinding<'_, S> {
    fn Receiver<T: Any>(&self) -> IDLResult<Rc<T>> {
        Native::<T, S>(&**self.store, self.receiver).ok_or_else(Illegal)
    }
    fn Wrap(&self, native: Rc<dyn ScriptNativeObject>) -> HostObjectRef {
        store::Wrapper(&**self.store, native)
    }
    fn Event(&self) -> IDLResult<Rc<RefCell<IDBVersionChangeEvent>>> {
        self.store
            .IDBBoundEvent(self.receiver)
            .and_then(|event| event.Typed::<IDBVersionChangeEvent>())
            .ok_or_else(Illegal)
    }
}

fn Units(value: &DOMString) -> Vec<u16> {
    value.ToUnits()
}

fn Direction(direction: idl::IDBCursorDirection) -> CursorDirection {
    match direction {
        idl::IDBCursorDirection::Next => CursorDirection::Next,
        idl::IDBCursorDirection::Nextunique => CursorDirection::NextNoDuplicate,
        idl::IDBCursorDirection::Prev => CursorDirection::Prev,
        idl::IDBCursorDirection::Prevunique => CursorDirection::PrevNoDuplicate,
    }
}

// cpp: third_party/blink/renderer/modules/indexeddb/idb_factory.cc
impl<S: IndexedDBStore> idl::IDBFactoryImpl for IndexedDBBinding<'_, S> {
    fn open(&mut self, name: DOMString, version: Option<u64>) -> IDLResult<HostObjectRef> {
        self.Receiver::<IDBFactory>()?;
        let request = factory::Open(self.store, Units(&name), version)?;
        Ok(self.Wrap(request))
    }
    fn deleteDatabase(&mut self, name: DOMString) -> IDLResult<HostObjectRef> {
        self.Receiver::<IDBFactory>()?;
        let request = factory::DeleteDatabase(self.store, Units(&name))?;
        Ok(self.Wrap(request))
    }
    fn cmp(&mut self, first: HostValue, second: HostValue) -> IDLResult<i16> {
        self.Receiver::<IDBFactory>()?;
        factory::Cmp(&mut **self.runtime.borrow_mut(), &first, &second)
    }
    fn GetDatabaseInfo(&mut self) -> IDLResult<HostValue> {
        self.Receiver::<IDBFactory>()?;
        factory::Databases(self.store, &mut **self.runtime.borrow_mut())
    }
}

// cpp: third_party/blink/renderer/modules/indexeddb/idb_request.cc
impl<S: IndexedDBStore> idl::IDBRequestImpl for IndexedDBBinding<'_, S> {
    fn result(&self) -> IDLResult<HostValue> {
        let request = self.Receiver::<IDBRequest>()?;
        request.ResultValue(&**self.store, &mut **self.runtime.borrow_mut())
    }
    fn error(&self) -> IDLResult<HostValue> {
        self.Receiver::<IDBRequest>()?.ErrorValue(&**self.store)
    }
    fn source(&self) -> IDLResult<HostValue> {
        Ok(self.Receiver::<IDBRequest>()?.SourceValue(&**self.store))
    }
    fn transaction(&self) -> IDLResult<Option<HostObjectRef>> {
        let request = self.Receiver::<IDBRequest>()?;
        Ok(request.Transaction().map(|transaction| self.Wrap(transaction)))
    }
    fn readyState(&self) -> IDLResult<idl::IDBRequestReadyState> {
        Ok(if self.Receiver::<IDBRequest>()?.ReadyStateDone() {
            idl::IDBRequestReadyState::Done
        } else {
            idl::IDBRequestReadyState::Pending
        })
    }
}

// cpp: third_party/blink/renderer/modules/indexeddb/idb_database.cc
impl<S: IndexedDBStore> idl::IDBDatabaseImpl for IndexedDBBinding<'_, S> {
    fn name(&self) -> IDLResult<DOMString> {
        Ok(DOMString::FromUnits(&self.Receiver::<IDBDatabase>()?.Metadata().name))
    }
    fn version(&self) -> IDLResult<u64> {
        Ok(self.Receiver::<IDBDatabase>()?.Metadata().version.max(0) as u64)
    }
    fn objectStoreNames(&self) -> IDLResult<HostObjectRef> {
        Ok(self.Wrap(self.Receiver::<IDBDatabase>()?.ObjectStoreNames()))
    }
    fn transaction(
        &mut self,
        store_names: HostValue,
        mode: idl::IDBTransactionMode,
        options: idl::IDBTransactionOptions,
    ) -> IDLResult<HostObjectRef> {
        let database = self.Receiver::<IDBDatabase>()?;
        let mode = match mode {
            idl::IDBTransactionMode::Readonly => TransactionMode::ReadOnly,
            idl::IDBTransactionMode::Readwrite => TransactionMode::ReadWrite,
            idl::IDBTransactionMode::Versionchange => TransactionMode::VersionChange,
        };
        let durability = match options.durability {
            idl::IDBTransactionDurability::Default => Durability::Default,
            idl::IDBTransactionDurability::Strict => Durability::Strict,
            idl::IDBTransactionDurability::Relaxed => Durability::Relaxed,
        };
        let transaction = database.Transaction(self.store, &store_names, mode, durability)?;
        Ok(self.Wrap(transaction))
    }
    fn close(&mut self) -> IDLResult<()> {
        self.Receiver::<IDBDatabase>()?.Close(self.store);
        Ok(())
    }
    fn createObjectStore(&mut self, name: DOMString, options: idl::IDBObjectStoreParameters) -> IDLResult<HostObjectRef> {
        let database = self.Receiver::<IDBDatabase>()?;
        let key_path = value::KeyPathFromValue(&options.keyPath);
        let object_store = database.CreateObjectStore(self.store, Units(&name), key_path, options.autoIncrement)?;
        Ok(self.Wrap(object_store))
    }
    fn deleteObjectStore(&mut self, name: DOMString) -> IDLResult<()> {
        self.Receiver::<IDBDatabase>()?.DeleteObjectStore(self.store, &Units(&name))
    }
}

// cpp: third_party/blink/renderer/modules/indexeddb/idb_transaction.cc
impl<S: IndexedDBStore> idl::IDBTransactionImpl for IndexedDBBinding<'_, S> {
    fn objectStoreNames(&self) -> IDLResult<HostObjectRef> {
        Ok(self.Wrap(self.Receiver::<IDBTransaction>()?.ObjectStoreNamesList()))
    }
    fn mode(&self) -> IDLResult<idl::IDBTransactionMode> {
        Ok(match self.Receiver::<IDBTransaction>()?.mode {
            TransactionMode::ReadOnly => idl::IDBTransactionMode::Readonly,
            TransactionMode::ReadWrite => idl::IDBTransactionMode::Readwrite,
            TransactionMode::VersionChange => idl::IDBTransactionMode::Versionchange,
        })
    }
    fn durability(&self) -> IDLResult<idl::IDBTransactionDurability> {
        Ok(match self.Receiver::<IDBTransaction>()?.durability {
            Durability::Default => idl::IDBTransactionDurability::Default,
            Durability::Strict => idl::IDBTransactionDurability::Strict,
            Durability::Relaxed => idl::IDBTransactionDurability::Relaxed,
        })
    }
    fn db(&self) -> IDLResult<HostObjectRef> {
        Ok(self.Wrap(self.Receiver::<IDBTransaction>()?.database.clone()))
    }
    fn error(&self) -> IDLResult<HostValue> {
        Ok(self.Receiver::<IDBTransaction>()?.ErrorValue(&**self.store))
    }
    /// IDBTransaction::objectStore (idb_transaction.cc:172-219).
    fn objectStore(&mut self, name: DOMString) -> IDLResult<HostObjectRef> {
        let transaction = self.Receiver::<IDBTransaction>()?;
        if transaction.IsFinished() || transaction.IsFinishing() {
            return Err(IDLException::DOM("InvalidStateError", "The transaction has finished."));
        }
        let name = Units(&name);
        if !transaction.IsVersionChange() && !transaction.scope.contains(&name) {
            return Err(IDLException::DOM("NotFoundError", "The specified object store was not found."));
        }
        let Some(id) = transaction.database.Metadata().FindObjectStoreId(&name) else {
            return Err(IDLException::DOM("NotFoundError", "The specified object store was not found."));
        };
        Ok(self.Wrap(transaction.ObjectStoreFor(id, &name)))
    }
    fn commit(&mut self) -> IDLResult<()> {
        self.Receiver::<IDBTransaction>()?.Commit(self.store)
    }
    fn abort(&mut self) -> IDLResult<()> {
        self.Receiver::<IDBTransaction>()?.Abort(self.store)
    }
}

// cpp: third_party/blink/renderer/modules/indexeddb/idb_object_store.cc
impl<S: IndexedDBStore> idl::IDBObjectStoreImpl for IndexedDBBinding<'_, S> {
    fn name(&self) -> IDLResult<DOMString> {
        Ok(DOMString::FromUnits(&self.Receiver::<IDBObjectStore>()?.Name()))
    }
    fn setName(&mut self, value: DOMString) -> IDLResult<()> {
        self.Receiver::<IDBObjectStore>()?.SetName(self.store, Units(&value))
    }
    fn keyPath(&self) -> IDLResult<HostValue> {
        let object_store = self.Receiver::<IDBObjectStore>()?;
        Ok(object_store
            .Metadata()
            .map_or(HostValue::Null(Default::default()), |metadata| value::KeyPathToValue(&metadata.key_path)))
    }
    fn indexNames(&self) -> IDLResult<HostObjectRef> {
        Ok(self.Wrap(self.Receiver::<IDBObjectStore>()?.IndexNames()))
    }
    fn transaction(&self) -> IDLResult<HostObjectRef> {
        Ok(self.Wrap(self.Receiver::<IDBObjectStore>()?.transaction.clone()))
    }
    fn autoIncrement(&self) -> IDLResult<bool> {
        Ok(self
            .Receiver::<IDBObjectStore>()?
            .Metadata()
            .is_some_and(|metadata| metadata.auto_increment))
    }
    fn put(&mut self, value: HostValue, key: Option<HostValue>) -> IDLResult<HostObjectRef> {
        let object_store = self.Receiver::<IDBObjectStore>()?;
        let request = object_store.Put(self.store, &mut **self.runtime.borrow_mut(), &value, key, PutMode::AddOrUpdate)?;
        Ok(self.Wrap(request))
    }
    fn add(&mut self, value: HostValue, key: Option<HostValue>) -> IDLResult<HostObjectRef> {
        let object_store = self.Receiver::<IDBObjectStore>()?;
        let request = object_store.Put(self.store, &mut **self.runtime.borrow_mut(), &value, key, PutMode::AddOnly)?;
        Ok(self.Wrap(request))
    }
    fn Delete(&mut self, key: HostValue) -> IDLResult<HostObjectRef> {
        let object_store = self.Receiver::<IDBObjectStore>()?;
        let request = object_store.Delete(self.store, &mut **self.runtime.borrow_mut(), &key)?;
        Ok(self.Wrap(request))
    }
    fn clear(&mut self) -> IDLResult<HostObjectRef> {
        let request = self.Receiver::<IDBObjectStore>()?.Clear(self.store)?;
        Ok(self.Wrap(request))
    }
    fn get(&mut self, key: HostValue) -> IDLResult<HostObjectRef> {
        let object_store = self.Receiver::<IDBObjectStore>()?;
        let request = object_store.Get(self.store, &mut **self.runtime.borrow_mut(), &key, false)?;
        Ok(self.Wrap(request))
    }
    fn getKey(&mut self, key: HostValue) -> IDLResult<HostObjectRef> {
        let object_store = self.Receiver::<IDBObjectStore>()?;
        let request = object_store.Get(self.store, &mut **self.runtime.borrow_mut(), &key, true)?;
        Ok(self.Wrap(request))
    }
    fn getAll(&mut self, query_or_options: HostValue, count: Option<u32>) -> IDLResult<HostObjectRef> {
        let object_store = self.Receiver::<IDBObjectStore>()?;
        let request =
            object_store.GetAll(self.store, &mut **self.runtime.borrow_mut(), &query_or_options, count, false)?;
        Ok(self.Wrap(request))
    }
    fn getAllKeys(&mut self, query_or_options: HostValue, count: Option<u32>) -> IDLResult<HostObjectRef> {
        let object_store = self.Receiver::<IDBObjectStore>()?;
        let request =
            object_store.GetAll(self.store, &mut **self.runtime.borrow_mut(), &query_or_options, count, true)?;
        Ok(self.Wrap(request))
    }
    fn count(&mut self, key: HostValue) -> IDLResult<HostObjectRef> {
        let object_store = self.Receiver::<IDBObjectStore>()?;
        let request = object_store.Count(self.store, &mut **self.runtime.borrow_mut(), &key)?;
        Ok(self.Wrap(request))
    }
    fn openCursor(&mut self, range: HostValue, direction: idl::IDBCursorDirection) -> IDLResult<HostObjectRef> {
        let object_store = self.Receiver::<IDBObjectStore>()?;
        let request = cursor::OpenCursor(
            self.store,
            &mut **self.runtime.borrow_mut(),
            CursorSource::ObjectStore(object_store),
            &range,
            Direction(direction),
            false,
        )?;
        Ok(self.Wrap(request))
    }
    fn openKeyCursor(&mut self, range: HostValue, direction: idl::IDBCursorDirection) -> IDLResult<HostObjectRef> {
        let object_store = self.Receiver::<IDBObjectStore>()?;
        let request = cursor::OpenCursor(
            self.store,
            &mut **self.runtime.borrow_mut(),
            CursorSource::ObjectStore(object_store),
            &range,
            Direction(direction),
            true,
        )?;
        Ok(self.Wrap(request))
    }
    fn index(&mut self, name: DOMString) -> IDLResult<HostObjectRef> {
        let index = self.Receiver::<IDBObjectStore>()?.Index(&Units(&name))?;
        Ok(self.Wrap(index))
    }
    fn createIndex(
        &mut self,
        name: DOMString,
        key_path: HostValue,
        options: idl::IDBIndexParameters,
    ) -> IDLResult<HostObjectRef> {
        let object_store = self.Receiver::<IDBObjectStore>()?;
        let key_path = value::KeyPathFromValue(&key_path);
        let index = object_store.CreateIndex(self.store, Units(&name), key_path, options.unique, options.multiEntry)?;
        Ok(self.Wrap(index))
    }
    fn deleteIndex(&mut self, name: DOMString) -> IDLResult<()> {
        self.Receiver::<IDBObjectStore>()?.DeleteIndex(self.store, &Units(&name))
    }
}

// cpp: third_party/blink/renderer/modules/indexeddb/idb_index.cc
impl<S: IndexedDBStore> idl::IDBIndexImpl for IndexedDBBinding<'_, S> {
    fn name(&self) -> IDLResult<DOMString> {
        Ok(DOMString::FromUnits(&self.Receiver::<IDBIndex>()?.Name()))
    }
    fn setName(&mut self, value: DOMString) -> IDLResult<()> {
        self.Receiver::<IDBIndex>()?.SetName(self.store, Units(&value))
    }
    fn objectStore(&self) -> IDLResult<HostObjectRef> {
        Ok(self.Wrap(self.Receiver::<IDBIndex>()?.object_store.clone()))
    }
    fn keyPath(&self) -> IDLResult<HostValue> {
        Ok(self
            .Receiver::<IDBIndex>()?
            .Metadata()
            .map_or(HostValue::Null(Default::default()), |metadata| value::KeyPathToValue(&metadata.key_path)))
    }
    fn multiEntry(&self) -> IDLResult<bool> {
        Ok(self.Receiver::<IDBIndex>()?.Metadata().is_some_and(|metadata| metadata.multi_entry))
    }
    fn unique(&self) -> IDLResult<bool> {
        Ok(self.Receiver::<IDBIndex>()?.Metadata().is_some_and(|metadata| metadata.unique))
    }
    fn get(&mut self, key: HostValue) -> IDLResult<HostObjectRef> {
        let index = self.Receiver::<IDBIndex>()?;
        let request = index.Get(self.store, &mut **self.runtime.borrow_mut(), &key, false)?;
        Ok(self.Wrap(request))
    }
    fn getKey(&mut self, key: HostValue) -> IDLResult<HostObjectRef> {
        let index = self.Receiver::<IDBIndex>()?;
        let request = index.Get(self.store, &mut **self.runtime.borrow_mut(), &key, true)?;
        Ok(self.Wrap(request))
    }
    fn getAll(&mut self, query_or_options: HostValue, count: Option<u32>) -> IDLResult<HostObjectRef> {
        let index = self.Receiver::<IDBIndex>()?;
        let request = index.GetAll(self.store, &mut **self.runtime.borrow_mut(), &query_or_options, count, false)?;
        Ok(self.Wrap(request))
    }
    fn getAllKeys(&mut self, query_or_options: HostValue, count: Option<u32>) -> IDLResult<HostObjectRef> {
        let index = self.Receiver::<IDBIndex>()?;
        let request = index.GetAll(self.store, &mut **self.runtime.borrow_mut(), &query_or_options, count, true)?;
        Ok(self.Wrap(request))
    }
    fn count(&mut self, key: HostValue) -> IDLResult<HostObjectRef> {
        let index = self.Receiver::<IDBIndex>()?;
        let request = index.Count(self.store, &mut **self.runtime.borrow_mut(), &key)?;
        Ok(self.Wrap(request))
    }
    fn openCursor(&mut self, range: HostValue, direction: idl::IDBCursorDirection) -> IDLResult<HostObjectRef> {
        let index = self.Receiver::<IDBIndex>()?;
        let request = cursor::OpenCursor(
            self.store,
            &mut **self.runtime.borrow_mut(),
            CursorSource::Index(index),
            &range,
            Direction(direction),
            false,
        )?;
        Ok(self.Wrap(request))
    }
    fn openKeyCursor(&mut self, range: HostValue, direction: idl::IDBCursorDirection) -> IDLResult<HostObjectRef> {
        let index = self.Receiver::<IDBIndex>()?;
        let request = cursor::OpenCursor(
            self.store,
            &mut **self.runtime.borrow_mut(),
            CursorSource::Index(index),
            &range,
            Direction(direction),
            true,
        )?;
        Ok(self.Wrap(request))
    }
}

// cpp: third_party/blink/renderer/modules/indexeddb/idb_cursor.cc
impl<S: IndexedDBStore> idl::IDBCursorImpl for IndexedDBBinding<'_, S> {
    fn source(&self) -> IDLResult<HostValue> {
        Ok(self.Receiver::<IDBCursor>()?.SourceValue(&**self.store))
    }
    fn direction(&self) -> IDLResult<idl::IDBCursorDirection> {
        Ok(match self.Receiver::<IDBCursor>()?.Direction() {
            CursorDirection::Next => idl::IDBCursorDirection::Next,
            CursorDirection::NextNoDuplicate => idl::IDBCursorDirection::Nextunique,
            CursorDirection::Prev => idl::IDBCursorDirection::Prev,
            CursorDirection::PrevNoDuplicate => idl::IDBCursorDirection::Prevunique,
        })
    }
    fn key(&self) -> IDLResult<HostValue> {
        let cursor = self.Receiver::<IDBCursor>()?;
        Ok(cursor.KeyValue(&**self.store, &mut **self.runtime.borrow_mut()))
    }
    fn primaryKey(&self) -> IDLResult<HostValue> {
        let cursor = self.Receiver::<IDBCursor>()?;
        Ok(cursor.PrimaryKeyValue(&**self.store, &mut **self.runtime.borrow_mut()))
    }
    fn request(&self) -> IDLResult<HostObjectRef> {
        let request = self.Receiver::<IDBCursor>()?.Request().ok_or_else(Illegal)?;
        Ok(self.Wrap(request))
    }
    fn advance(&mut self, count: u32) -> IDLResult<()> {
        self.Receiver::<IDBCursor>()?.Advance(self.store, count)
    }
    fn Continue(&mut self, key: HostValue) -> IDLResult<()> {
        let cursor = self.Receiver::<IDBCursor>()?;
        cursor.Continue(self.store, &mut **self.runtime.borrow_mut(), &key)
    }
    fn continuePrimaryKey(&mut self, key: HostValue, primary_key: HostValue) -> IDLResult<()> {
        let cursor = self.Receiver::<IDBCursor>()?;
        cursor.ContinuePrimaryKey(self.store, &mut **self.runtime.borrow_mut(), &key, &primary_key)
    }
    fn update(&mut self, value: HostValue) -> IDLResult<HostObjectRef> {
        let cursor = self.Receiver::<IDBCursor>()?;
        let request = cursor.Update(self.store, &mut **self.runtime.borrow_mut(), &value)?;
        Ok(self.Wrap(request))
    }
    fn Delete(&mut self) -> IDLResult<HostObjectRef> {
        let request = self.Receiver::<IDBCursor>()?.Delete(self.store)?;
        Ok(self.Wrap(request))
    }
}

// cpp: third_party/blink/renderer/modules/indexeddb/idb_cursor_with_value.cc
impl<S: IndexedDBStore> idl::IDBCursorWithValueImpl for IndexedDBBinding<'_, S> {
    fn value(&self) -> IDLResult<HostValue> {
        let cursor = self.Receiver::<IDBCursor>()?;
        Ok(cursor.Value(&**self.store, &mut **self.runtime.borrow_mut()))
    }
}

// cpp: third_party/blink/renderer/modules/indexeddb/idb_key_range.cc
impl<S: IndexedDBStore> idl::IDBKeyRangeImpl for IndexedDBBinding<'_, S> {
    fn LowerValue(&self) -> IDLResult<HostValue> {
        let range = self.Receiver::<KeyRange>()?;
        Ok(value::OptionalKeyToValue(&mut **self.runtime.borrow_mut(), range.range.lower.as_ref()))
    }
    fn UpperValue(&self) -> IDLResult<HostValue> {
        let range = self.Receiver::<KeyRange>()?;
        Ok(value::OptionalKeyToValue(&mut **self.runtime.borrow_mut(), range.range.upper.as_ref()))
    }
    fn lowerOpen(&self) -> IDLResult<bool> {
        Ok(self.Receiver::<KeyRange>()?.range.lower_open)
    }
    fn upperOpen(&self) -> IDLResult<bool> {
        Ok(self.Receiver::<KeyRange>()?.range.upper_open)
    }
    fn only(&mut self, value: HostValue) -> IDLResult<HostObjectRef> {
        let range = KeyRange::Only(&mut **self.runtime.borrow_mut(), &value)?;
        Ok(self.Wrap(range))
    }
    fn lowerBound(&mut self, bound: HostValue, open: bool) -> IDLResult<HostObjectRef> {
        let range = KeyRange::LowerBound(&mut **self.runtime.borrow_mut(), &bound, open)?;
        Ok(self.Wrap(range))
    }
    fn upperBound(&mut self, bound: HostValue, open: bool) -> IDLResult<HostObjectRef> {
        let range = KeyRange::UpperBound(&mut **self.runtime.borrow_mut(), &bound, open)?;
        Ok(self.Wrap(range))
    }
    fn bound(&mut self, lower: HostValue, upper: HostValue, lower_open: bool, upper_open: bool) -> IDLResult<HostObjectRef> {
        let range = KeyRange::Bound(&mut **self.runtime.borrow_mut(), &lower, &upper, lower_open, upper_open)?;
        Ok(self.Wrap(range))
    }
    fn includes(&mut self, key: HostValue) -> IDLResult<bool> {
        let range = self.Receiver::<KeyRange>()?;
        let key = value::RequireKey(&mut **self.runtime.borrow_mut(), &key)?;
        Ok(key_range::Includes(&range.range, &key))
    }
}

// cpp: third_party/blink/renderer/modules/indexeddb/idb_version_change_event.cc
impl<S: IndexedDBStore> idl::IDBVersionChangeEventImpl for IndexedDBBinding<'_, S> {
    /// IDBVersionChangeEvent::Create(type, initializer)
    /// (idb_version_change_event.cc:49-64).
    fn Constructor(&mut self, event_type: DOMString, init: idl::IDBVersionChangeEventInit) -> IDLResult<HostObjectRef> {
        let clock = self.store.IDBEventClock().ok_or_else(Illegal)?;
        let event = IDBVersionChangeEvent::WithInitializer(
            &event_type.ToText(),
            &EventInit {
                bubbles: init.bubbles,
                cancelable: init.cancelable,
                composed: init.composed,
            },
            init.oldVersion,
            init.newVersion,
            init.dataLoss,
            clock.as_ref(),
        );
        let native = EventRef::FromShared(Rc::new(RefCell::new(event)));
        let id = self.store.BindIDBConstructedEvent(&native);
        Ok(HostObjectRef { id })
    }
    fn oldVersion(&self) -> IDLResult<u64> {
        Ok(self.Event()?.borrow().oldVersion())
    }
    fn newVersion(&self) -> IDLResult<Option<u64>> {
        Ok(self.Event()?.borrow().newVersion())
    }
    fn dataLoss(&self) -> IDLResult<idl::IDBDataLossAmount> {
        Ok(self.Event()?.borrow().dataLoss())
    }
    fn dataLossMessage(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Event()?.borrow().dataLossMessage().to_owned()))
    }
}

// cpp: third_party/blink/renderer/core/dom/dom_string_list.cc
impl<S: IndexedDBStore> idl::DOMStringListImpl for IndexedDBBinding<'_, S> {
    fn length(&self) -> IDLResult<u32> {
        Ok(self.Receiver::<DOMStringList>()?.length())
    }
    fn item(&mut self, index: u32) -> IDLResult<Option<DOMString>> {
        Ok(self.Receiver::<DOMStringList>()?.item(index).map(DOMString::FromUnits))
    }
    fn contains(&mut self, string: DOMString) -> IDLResult<bool> {
        Ok(self.Receiver::<DOMStringList>()?.contains(&Units(&string)))
    }
    fn iterationItem(&mut self, index: u32) -> IDLResult<Option<DOMString>> {
        Ok(self.Receiver::<DOMStringList>()?.item(index).map(DOMString::FromUnits))
    }
}

// ------------------------------------------------------------ routing

/// The interfaces wrapper `id` implements, most derived first.
fn ReceiverInterfaces<S: IndexedDBStore>(store: &S, id: u64) -> Option<&'static [&'static str]> {
    if let Some(native) = store.ScriptObject(id) {
        return match native.ScriptInterfaceName() {
            "IDBFactory" => Some(&["IDBFactory"]),
            "IDBRequest" => Some(&["IDBRequest"]),
            "IDBOpenDBRequest" => Some(&["IDBOpenDBRequest", "IDBRequest"]),
            "IDBDatabase" => Some(&["IDBDatabase"]),
            "IDBTransaction" => Some(&["IDBTransaction"]),
            "IDBObjectStore" => Some(&["IDBObjectStore"]),
            "IDBIndex" => Some(&["IDBIndex"]),
            "IDBCursor" => Some(&["IDBCursor"]),
            "IDBCursorWithValue" => Some(&["IDBCursorWithValue", "IDBCursor"]),
            "IDBKeyRange" => Some(&["IDBKeyRange"]),
            "DOMStringList" => Some(&["DOMStringList"]),
            _ => None,
        };
    }
    let event = store.IDBBoundEvent(id)?;
    let is_version_change = event.borrow().InterfaceName() == "IDBVersionChangeEvent";
    if is_version_change {
        Some(VERSION_CHANGE_EVENT)
    } else {
        None
    }
}

const VERSION_CHANGE_EVENT: &[&str] = &["IDBVersionChangeEvent"];
const KEY_RANGE: &[&str] = &["IDBKeyRange"];

/// Whether wrapper `receiver` implements this area's `interface`; None
/// for another area's interface.
pub fn Implements<S: IndexedDBStore>(store: &S, receiver: u64, interface: &str) -> Option<bool> {
    if !INDEXEDDB_INTERFACES.contains(&interface) {
        return None;
    }
    Some(ReceiverInterfaces(store, receiver).is_some_and(|interfaces| interfaces.contains(&interface)))
}

fn Entry(interface: &str) -> Option<&'static webapi_bindings::idl::IDLInterfaceEntry> {
    Some(match interface {
        "IDBFactory" => &idl::IDBFactory_INTERFACE,
        "IDBRequest" => &idl::IDBRequest_INTERFACE,
        "IDBOpenDBRequest" => &idl::IDBOpenDBRequest_INTERFACE,
        "IDBDatabase" => &idl::IDBDatabase_INTERFACE,
        "IDBTransaction" => &idl::IDBTransaction_INTERFACE,
        "IDBObjectStore" => &idl::IDBObjectStore_INTERFACE,
        "IDBIndex" => &idl::IDBIndex_INTERFACE,
        "IDBCursor" => &idl::IDBCursor_INTERFACE,
        "IDBCursorWithValue" => &idl::IDBCursorWithValue_INTERFACE,
        "IDBKeyRange" => &idl::IDBKeyRange_INTERFACE,
        "IDBVersionChangeEvent" => &idl::IDBVersionChangeEvent_INTERFACE,
        "DOMStringList" => &idl::DOMStringList_INTERFACE,
        _ => return None,
    })
}

/// Whether `interface` declares `member` (an iterable as `__idlIterate`).
fn DeclaresMember(interface: &str, member: &str) -> bool {
    Entry(interface).is_some_and(|entry| {
        entry.Member(member).is_some() || (member == "__idlIterate" && entry.iterable.is_some())
    })
}

/// Run one generated member on its declaring interface.
fn RunMember<S: IndexedDBStore>(
    store: &Rc<S>,
    runtime: &mut dyn JavaScriptHostRuntime,
    receiver: u64,
    interfaces: &[&str],
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> HostResult {
    let _trace = browser_tracing::span("indexeddb", "IndexedDB.Member");
    if store.IsContextDestroyed() {
        return HostResult::Failure(
            JavaScriptExceptionKind::kRuntimeError,
            "the Window execution context is destroyed",
        );
    }
    let mut binding = IndexedDBBinding {
        store,
        runtime: RefCell::new(runtime),
        receiver,
    };
    for interface in interfaces {
        if operation != IDLOperation::Construct && !DeclaresMember(interface, member) {
            continue;
        }
        let result = match *interface {
            "IDBFactory" => idl::DispatchIDBFactory(&mut binding, operation, member, arguments),
            "IDBRequest" => idl::DispatchIDBRequest(&mut binding, operation, member, arguments),
            "IDBDatabase" => idl::DispatchIDBDatabase(&mut binding, operation, member, arguments),
            "IDBTransaction" => idl::DispatchIDBTransaction(&mut binding, operation, member, arguments),
            "IDBObjectStore" => idl::DispatchIDBObjectStore(&mut binding, operation, member, arguments),
            "IDBIndex" => idl::DispatchIDBIndex(&mut binding, operation, member, arguments),
            "IDBCursor" => idl::DispatchIDBCursor(&mut binding, operation, member, arguments),
            "IDBCursorWithValue" => idl::DispatchIDBCursorWithValue(&mut binding, operation, member, arguments),
            "IDBKeyRange" => idl::DispatchIDBKeyRange(&mut binding, operation, member, arguments),
            "IDBVersionChangeEvent" => idl::DispatchIDBVersionChangeEvent(&mut binding, operation, member, arguments),
            "DOMStringList" => idl::DispatchDOMStringList(&mut binding, operation, member, arguments),
            _ => None,
        };
        if let Some(result) = result.filter(|result| result.handled) {
            // The receiver's kept script values and native edges.
            if let Some(object) = store.ScriptObject(receiver) {
                store.Trace(object);
            }
            return result;
        }
    }
    HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation")
}

/// The generated members of this area on the Window store's wrappers
/// (getters, setters, operations), IDBVersionChangeEvent's constructor and
/// IDBKeyRange's static operations, prepared as a continuation with the
/// realm runtime. `local` resolves a receiver or argument to its wrapper id
/// in the store's namespace.
pub fn PrepareIndexedDBMember<S: IndexedDBStore>(
    store: &Rc<S>,
    call: &HostCall<'_>,
    local: &dyn Fn(&HostValue) -> Option<u64>,
) -> Option<HostContinuation> {
    let (receiver, interfaces, operation, member, arguments): (
        u64,
        &'static [&'static str],
        IDLOperation,
        String,
        &[HostValue],
    ) = match GeneratedCall::Read(call)? {
        GeneratedCall::Construct { interface: "IDBVersionChangeEvent", arguments } => (
            0,
            VERSION_CHANGE_EVENT,
            IDLOperation::Construct,
            "constructor".into(),
            arguments,
        ),
        GeneratedCall::Static {
            interface: "IDBKeyRange",
            member,
            arguments,
        } => (0, KEY_RANGE, IDLOperation::Call, member.into(), arguments),
        GeneratedCall::Getter {
            receiver,
            interface,
            member,
        } if INDEXEDDB_INTERFACES.contains(&interface) => {
            let id = local(receiver)?;
            (id, ReceiverInterfaces(&**store, id)?, IDLOperation::Get, member.into(), &[])
        }
        GeneratedCall::Setter {
            receiver,
            interface,
            member,
            value,
        } if INDEXEDDB_INTERFACES.contains(&interface) => {
            let id = local(receiver)?;
            (
                id,
                ReceiverInterfaces(&**store, id)?,
                IDLOperation::Set,
                member.into(),
                std::slice::from_ref(value),
            )
        }
        GeneratedCall::Operation {
            receiver,
            member,
            arguments,
        } if !member.starts_with("__") || member == "__idlIterate" => {
            let id = local(receiver)?;
            let interfaces = ReceiverInterfaces(&**store, id)?;
            if !interfaces.iter().any(|interface| DeclaresMember(interface, member)) {
                return None;
            }
            (id, interfaces, IDLOperation::Call, member.into(), arguments)
        }
        _ => return None,
    };
    // An `any` argument that is a wrapper of this store (an IDBKeyRange)
    // crosses as that wrapper.
    let arguments: Vec<HostValue> = arguments
        .iter()
        .map(|argument| match local(argument) {
            Some(id) if store.ScriptObject(id).is_some() => HostValue::Object(HostObjectRef { id }),
            _ => argument.clone(),
        })
        .collect();
    let owner = store.clone();
    Some(Box::new(move |runtime| {
        RunMember(&owner, runtime, receiver, interfaces, operation, &member, &arguments)
    }))
}
