//! WebAPI IndexedDB area (Blink third_party/blink/renderer/modules/indexeddb
//! at 6c1d401f): `indexedDB` and the IDB* objects over the Window's wrapper
//! store and the process's IndexedDB backend (`indexed_db`).
//!
//! Structure (one module per Blink class):
//!
//! - [`factory`]: IDBFactory (open, deleteDatabase, databases, cmp) and the
//!   IDBFactoryClient callbacks of an IDBOpenDBRequest (blocked,
//!   upgradeneeded, success, error) over the backend's connection queue.
//! - [`database`]: IDBDatabase (transaction, createObjectStore,
//!   deleteObjectStore, close, versionchange).
//! - [`transaction`]: IDBTransaction (active / inactive / committing /
//!   aborting / finished, auto-commit after the last request's callbacks,
//!   abort with schema revert, complete / abort events).
//! - [`request`]: IDBRequest / IDBOpenDBRequest (result, error, readyState,
//!   the success / error dispatch along request -> transaction ->
//!   connection, abort-on-uncaught-exception).
//! - [`object_store`], [`index`], [`cursor`]: IDBObjectStore, IDBIndex,
//!   IDBCursor / IDBCursorWithValue.
//! - [`key_range`]: IDBKeyRange; [`dom_string_list`]: DOMStringList.
//! - [`version_change_event`]: IDBVersionChangeEvent and
//!   IDBEventDispatcher.
//! - [`value`]: keys and key paths over the structured clone
//!   (v8_binding_for_modules.cc), value (de)serialization through
//!   SerializedScriptValue and generated-key injection.
//! - [`members`]: the generated `<Name>Impl` traits and the routing of
//!   their calls; [`store`]: the Window store as this area borrows it
//!   ([`IndexedDBStore`], implemented by the facade) and the per-Window
//!   state.
//!
//! Timing: a request's backend operation runs when the request is made
//! (once its transaction started); its result is dispatched in a later task
//! on the database-access task source, in request order; a transaction
//! commits when it becomes inactive with no request outstanding
//! (IDBTransaction::SetActive) and fires `complete` in a later task.
//!
//! Not implemented: persistence (the backend lives in memory for the
//! process lifetime; see `indexed_db::in_memory`), Blob / File values
//! (IDBValueWrapper's blob handles: a Blob value fails to serialize),
//! getAllRecords / IDBRecord and the IDBGetAllOptions form of getAll /
//! getAllKeys, the `close` event (forced connection close), quota
//! accounting, workers, and the backend's push of version change
//! notifications to another thread's Window (polled every 100 ms while a
//! connection is open). DOMStringList has no indexed property access
//! (`list[i]`; item(), contains() and iteration work).
//!
//! Dependencies: `webapi_bindings`, `javascript`, `interaction` (the Window
//! store's natives, EventTargets and Events), the `indexed_db` root; never
//! `webapi` or another `webapi_*` area (crates/script/webapi/README.md,
//! `tools/crate_ladder`).
#![allow(non_snake_case)]

mod idl;
pub mod bindings;
pub mod cursor;
pub mod database;
pub mod dom_string_list;
pub mod factory;
pub mod index;
pub mod key_range;
pub mod members;
pub mod object_store;
pub mod request;
pub mod store;
pub mod transaction;
pub mod value;
pub mod version_change_event;

pub use factory::{FactoryOf, IDBFactory};
pub use members::{Implements, PrepareIndexedDBMember, INDEXEDDB_INTERFACES};
pub use store::{ContextDestroyed, DatabaseTask, IndexedDBStore, WindowIndexedDBState};
