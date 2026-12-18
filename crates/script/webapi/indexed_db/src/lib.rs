//! IndexedDB values and the browser-side backend boundary: a WebAPI
//! dependency-root package (crates/script/webapi), below the
//! `webapi_indexeddb` bindings and named by the embedding that provides the
//! backend.
//!
//! - [`key`], [`key_path`], [`key_range`], [`metadata`]: the values both
//!   sides of Chromium's mojom boundary share (blink::IDBKey,
//!   IDBKeyPath, IDBKeyRange, IDBDatabaseMetadata; modules/indexeddb and
//!   third_party/blink/public/common/indexeddb at 6c1d401f).
//! - [`backend`]: the mojom IDBFactory / IDBDatabase / IDBTransaction /
//!   IDBCursor interfaces as the [`IDBFactoryBackend`] trait.
//! - [`in_memory`]: [`InMemoryIndexedDB`], the process-lifetime backend
//!   standing in for content/browser/indexed_db. Persistence (Chromium's
//!   IndexedDBBackingStore over LevelDB / SQLite on disk) is not
//!   implemented: databases last as long as the process.
//!
//! It names no other crate.
#![allow(non_snake_case)]

pub mod backend;
pub mod in_memory;
pub mod key;
pub mod key_path;
pub mod key_range;
pub mod metadata;

pub use backend::{
    ConnectionId, CursorDirection, CursorPosition, Durability, FactoryRequestId,
    FactoryRequestState, IDBBlocked, IDBError, IDBException, IDBFactoryBackend, IDBIndexKeys,
    IDBRecord, IDBResult, IDBSource, IDBValue, PutMode, StorageKey, TransactionId,
    TransactionMode,
};
pub use in_memory::InMemoryIndexedDB;
pub use key::IDBKey;
pub use key_path::IDBKeyPath;
pub use key_range::IDBKeyRange;
pub use metadata::{IDBDatabaseMetadata, IDBIndexMetadata, IDBObjectStoreMetadata};
