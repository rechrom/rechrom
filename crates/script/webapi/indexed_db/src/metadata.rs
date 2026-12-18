//! IDBDatabaseMetadata, IDBObjectStoreMetadata and IDBIndexMetadata
//! (third_party/blink/renderer/modules/indexeddb/idb_metadata.h and
//! blink::IndexedDBDatabaseMetadata at 6c1d401f): the schema a connection
//! sees, by id.

use crate::key_path::IDBKeyPath;
use std::collections::BTreeMap;

/// IDBIndexMetadata.
#[derive(Clone, Debug, PartialEq)]
pub struct IDBIndexMetadata {
    pub id: i64,
    pub name: Vec<u16>,
    pub key_path: IDBKeyPath,
    pub unique: bool,
    pub multi_entry: bool,
}

/// IDBObjectStoreMetadata.
#[derive(Clone, Debug, PartialEq)]
pub struct IDBObjectStoreMetadata {
    pub id: i64,
    pub name: Vec<u16>,
    pub key_path: IDBKeyPath,
    pub auto_increment: bool,
    /// Indexes by id.
    pub indexes: BTreeMap<i64, IDBIndexMetadata>,
    pub max_index_id: i64,
}

impl IDBObjectStoreMetadata {
    /// IDBObjectStoreMetadata::kInvalidId.
    pub const INVALID_ID: i64 = -1;

    pub fn new(id: i64, name: Vec<u16>, key_path: IDBKeyPath, auto_increment: bool) -> Self {
        Self {
            id,
            name,
            key_path,
            auto_increment,
            indexes: BTreeMap::new(),
            max_index_id: 0,
        }
    }

    /// The id of the index named `name`.
    pub fn FindIndexId(&self, name: &[u16]) -> Option<i64> {
        self.indexes
            .values()
            .find(|index| index.name == name)
            .map(|index| index.id)
    }
}

/// IDBDatabaseMetadata.
#[derive(Clone, Debug, PartialEq)]
pub struct IDBDatabaseMetadata {
    pub name: Vec<u16>,
    /// The version; [`IDBDatabaseMetadata::NO_VERSION`] for a database that
    /// was never opened with one.
    pub version: i64,
    /// Object stores by id.
    pub object_stores: BTreeMap<i64, IDBObjectStoreMetadata>,
    pub max_object_store_id: i64,
}

impl IDBDatabaseMetadata {
    /// IDBDatabaseMetadata::kNoVersion: open() without a version.
    pub const NO_VERSION: i64 = -1;
    /// IDBDatabaseMetadata::kDefaultVersion: a new database's version.
    pub const DEFAULT_VERSION: i64 = 0;

    pub fn new(name: Vec<u16>) -> Self {
        Self {
            name,
            version: Self::DEFAULT_VERSION,
            object_stores: BTreeMap::new(),
            max_object_store_id: 0,
        }
    }

    /// IDBDatabase::FindObjectStoreId.
    pub fn FindObjectStoreId(&self, name: &[u16]) -> Option<i64> {
        self.object_stores
            .values()
            .find(|store| store.name == name)
            .map(|store| store.id)
    }

    /// The object store names in sorted order (IDBDatabase::
    /// objectStoreNames: DOMStringList::Sort, code-unit order).
    pub fn ObjectStoreNames(&self) -> Vec<Vec<u16>> {
        let mut names: Vec<Vec<u16>> =
            self.object_stores.values().map(|store| store.name.clone()).collect();
        names.sort();
        names
    }
}
