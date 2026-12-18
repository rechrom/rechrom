//! IDBIndex (modules/indexeddb/idb_index.{h,cc} at 6c1d401f): an index of
//! an object store as one transaction sees it, and its reads and cursors.

use crate::database::NOT_VERSION_CHANGE;
use crate::object_store::{self, IDBObjectStore};
use crate::request::{IDBRequest, RequestSource};
use crate::store::IndexedDBStore;
use indexed_db::{IDBIndexMetadata, IDBObjectStoreMetadata, IDBSource};
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{HostValue, JavaScriptHostRuntime};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use webapi_bindings::idl::{IDLException, IDLResult};

pub const INDEX_DELETED: &str = "The index or its object store has been deleted.";

/// IDBIndex.
pub struct IDBIndex {
    pub(crate) id: i64,
    pub(crate) object_store: Rc<IDBObjectStore>,
    name: RefCell<Vec<u16>>,
    deleted: Cell<bool>,
}

impl ScriptNativeObject for IDBIndex {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "IDBIndex"
    }
    // IDBIndex::Trace: object_store_.
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        visit(self.object_store.clone());
    }
}

impl IDBIndex {
    pub(crate) fn new(id: i64, name: Vec<u16>, object_store: Rc<IDBObjectStore>) -> Rc<Self> {
        Rc::new(Self {
            id,
            object_store,
            name: RefCell::new(name),
            deleted: Cell::new(false),
        })
    }

    pub fn Metadata(&self) -> Option<IDBIndexMetadata> {
        self.object_store
            .Metadata()
            .and_then(|metadata| metadata.indexes.get(&self.id).cloned())
    }
    /// IDBIndex::IsDeleted: the index or its object store.
    pub fn IsDeleted(&self) -> bool {
        self.deleted.get() || self.object_store.IsDeleted() || self.Metadata().is_none()
    }
    pub(crate) fn MarkDeleted(&self) {
        self.deleted.set(true);
    }
    pub(crate) fn RevertDeleted(&self, store: &IDBObjectStoreMetadata) {
        if let Some(metadata) = store.indexes.get(&self.id) {
            self.deleted.set(false);
            *self.name.borrow_mut() = metadata.name.clone();
        }
    }
    pub fn Name(&self) -> Vec<u16> {
        self.name.borrow().clone()
    }
    pub(crate) fn Source(&self) -> IDBSource {
        IDBSource {
            object_store_id: self.object_store.id,
            index_id: Some(self.id),
        }
    }

    fn CheckRead(&self) -> IDLResult<()> {
        if self.IsDeleted() {
            return Err(IDLException::DOM("InvalidStateError", INDEX_DELETED));
        }
        let transaction = &self.object_store.transaction;
        if !transaction.IsActive() {
            return Err(transaction.InactiveError());
        }
        Ok(())
    }

    /// IDBIndex::setName (idb_index.cc).
    pub(crate) fn SetName<S: IndexedDBStore>(&self, store: &Rc<S>, name: Vec<u16>) -> IDLResult<()> {
        let transaction = &self.object_store.transaction;
        if !transaction.IsVersionChange() {
            return Err(IDLException::DOM("InvalidStateError", NOT_VERSION_CHANGE));
        }
        if !transaction.IsActive() {
            return Err(transaction.InactiveError());
        }
        if self.IsDeleted() {
            return Err(IDLException::DOM("InvalidStateError", INDEX_DELETED));
        }
        if *self.name.borrow() == name {
            return Ok(());
        }
        if self
            .object_store
            .Metadata()
            .is_some_and(|metadata| metadata.FindIndexId(&name).is_some())
        {
            return Err(IDLException::DOM("ConstraintError", "An index with the specified name already exists."));
        }
        let _ = store
            .IDBBackend()
            .RenameIndex(transaction.id, self.object_store.id, self.id, &name);
        if let Some(index) = transaction
            .database
            .MetadataMut()
            .object_stores
            .get_mut(&self.object_store.id)
            .and_then(|metadata| metadata.indexes.get_mut(&self.id))
        {
            index.name = name.clone();
        }
        *self.name.borrow_mut() = name;
        Ok(())
    }

    pub(crate) fn Get<S: IndexedDBStore>(
        self: &Rc<Self>,
        store: &Rc<S>,
        runtime: &mut dyn JavaScriptHostRuntime,
        key: &HostValue,
        key_only: bool,
    ) -> IDLResult<Rc<IDBRequest>> {
        self.CheckRead()?;
        object_store::Get(
            store,
            runtime,
            &self.object_store.transaction,
            RequestSource::Index(self.clone()),
            self.Source(),
            self.object_store.InjectPath(),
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
        object_store::GetAll(
            store,
            runtime,
            &self.object_store.transaction,
            RequestSource::Index(self.clone()),
            self.Source(),
            self.object_store.InjectPath(),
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
        object_store::Count(
            store,
            runtime,
            &self.object_store.transaction,
            RequestSource::Index(self.clone()),
            self.Source(),
            key,
        )
    }
}
