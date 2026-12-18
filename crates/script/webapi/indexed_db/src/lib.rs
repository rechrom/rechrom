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
//! - [`context`]: [`IndexedDBContext`], the backend standing in for
//!   content/browser/indexed_db: in memory only ([`IndexedDBContext::new`],
//!   off-the-record / ephemeral profiles and tests) or over the profile's
//!   IndexedDB directory ([`IndexedDBContext::OnDisk`]).
//! - `backing_store`: the on-disk IndexedDBBackingStore: one file per
//!   database under a directory per storage key, each a checksummed log
//!   of committed write batches with compaction.
//!
//! It names no engine crate (only `sha2` for file names and the
//! `record_log` base root for the checksummed record log).
#![allow(non_snake_case)]

pub mod backend;
mod backing_store;
pub mod context;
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
pub use context::IndexedDBContext;
pub use key::IDBKey;
pub use key_path::IDBKeyPath;
pub use key_range::IDBKeyRange;
pub use metadata::{IDBDatabaseMetadata, IDBIndexMetadata, IDBObjectStoreMetadata};
