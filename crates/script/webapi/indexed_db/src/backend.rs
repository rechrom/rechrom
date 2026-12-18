//! The renderer -> browser IndexedDB boundary: Chromium's mojom IDBFactory,
//! IDBDatabase, IDBTransaction and IDBCursor interfaces
//! (third_party/blink/public/mojom/indexeddb/indexeddb.mojom at 6c1d401f)
//! as one Rust trait the embedding implements.
//!
//! Chromium's browser side (content/browser/indexed_db: IndexedDBContextImpl,
//! BucketContext, the connection coordinator, PartitionedLockManager and
//! the backing store over LevelDB / SQLite) answers every call
//! asynchronously over mojo. Rechrom's backend answers synchronously; the
//! renderer side (`webapi_indexeddb`) delivers each answer to script in a
//! later task on the Window's database-access task source, as IDBRequest's
//! mojo callbacks arrive. The backend is shared by every Window of the
//! process (each Page may run on its own document thread), so it is
//! `Send + Sync` and keyed by storage key.
//!
//! Where Chromium's browser pushes a notification to a renderer
//! (IDBDatabaseCallbacks::VersionChange, the connection coordinator's
//! OnBlocked), this boundary is pulled: the renderer polls
//! [`IDBFactoryBackend::PollFactoryRequest`] and
//! [`IDBFactoryBackend::TakeVersionChange`] (see `webapi_indexeddb`).

use crate::key::IDBKey;
use crate::key_range::IDBKeyRange;
use crate::metadata::{IDBDatabaseMetadata, IDBIndexMetadata, IDBObjectStoreMetadata};
use std::sync::Arc;

/// The storage key a database belongs to (blink::StorageKey; here the
/// serialized origin of a non-opaque Window).
pub type StorageKey = String;

/// One connection (an IDBDatabase; mojom::IDBDatabase).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ConnectionId(pub u64);

/// One transaction (mojom::IDBTransaction; IDBDatabase::NextTransactionId).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TransactionId(pub u64);

/// One open or deleteDatabase request in a database's connection queue
/// (mojom::IDBFactoryClient).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FactoryRequestId(pub u64);

/// mojom::IDBException, named as the DOMException it becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IDBException {
    UnknownError,
    ConstraintError,
    DataError,
    VersionError,
    AbortError,
    QuotaError,
    InvalidStateError,
    NotFoundError,
}

impl IDBException {
    /// The DOMException name.
    pub fn Name(self) -> &'static str {
        match self {
            IDBException::UnknownError => "UnknownError",
            IDBException::ConstraintError => "ConstraintError",
            IDBException::DataError => "DataError",
            IDBException::VersionError => "VersionError",
            IDBException::AbortError => "AbortError",
            IDBException::QuotaError => "QuotaExceededError",
            IDBException::InvalidStateError => "InvalidStateError",
            IDBException::NotFoundError => "NotFoundError",
        }
    }
}

/// mojom::IDBError.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IDBError {
    pub code: IDBException,
    pub message: String,
}

impl IDBError {
    pub fn new(code: IDBException, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

pub type IDBResult<T> = Result<T, IDBError>;

/// mojom::IDBTransactionMode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransactionMode {
    ReadOnly,
    ReadWrite,
    VersionChange,
}

/// mojom::IDBTransactionDurability.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Durability {
    #[default]
    Default,
    Strict,
    Relaxed,
}

/// mojom::IDBCursorDirection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CursorDirection {
    #[default]
    Next,
    NextNoDuplicate,
    Prev,
    PrevNoDuplicate,
}

impl CursorDirection {
    pub fn IsForward(self) -> bool {
        matches!(self, CursorDirection::Next | CursorDirection::NextNoDuplicate)
    }
    pub fn IsUnique(self) -> bool {
        matches!(
            self,
            CursorDirection::NextNoDuplicate | CursorDirection::PrevNoDuplicate
        )
    }
}

/// mojom::IDBPutMode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PutMode {
    /// put(): add or overwrite.
    AddOrUpdate,
    /// add(): a record with the key must not exist.
    AddOnly,
    /// IDBCursor::update: overwrite the cursor's record.
    CursorUpdate,
}

/// A stored value (blink::IDBValue's serialized bytes; no blob or file
/// handles: see `webapi_indexeddb` for what is missing).
#[derive(Clone, Debug, PartialEq)]
pub struct IDBValue {
    pub bytes: Arc<[u8]>,
}

/// The keys of one index for one record (blink::IDBIndexKeys).
#[derive(Clone, Debug, PartialEq)]
pub struct IDBIndexKeys {
    pub index_id: i64,
    pub keys: Vec<IDBKey>,
}

/// One record a read returns (mojom::IDBRecord / IDBReturnValue): the
/// source key (the index key for an index source, else the primary key),
/// the primary key and, unless the read is key-only, the value.
#[derive(Clone, Debug, PartialEq)]
pub struct IDBRecord {
    pub key: IDBKey,
    pub primary_key: IDBKey,
    pub value: Option<IDBValue>,
}

/// Where a cursor continues from (IDBCursor::Continue / Advance /
/// ContinuePrimaryKey over mojom::IDBCursor::Continue / Advance).
#[derive(Clone, Debug, PartialEq)]
pub enum CursorPosition {
    /// The first record of the range (openCursor).
    Start,
    /// The record after `current` (`count` records on, for advance()), or
    /// the first record at or past `target` (continue(key)) /
    /// `target_primary_key` (continuePrimaryKey).
    After {
        current_key: IDBKey,
        current_primary_key: IDBKey,
        target: Option<IDBKey>,
        target_primary_key: Option<IDBKey>,
        count: u32,
    },
}

/// Who reads: an object store, or one of its indexes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IDBSource {
    pub object_store_id: i64,
    pub index_id: Option<i64>,
}

/// Why a factory request still waits.
#[derive(Clone, Debug, PartialEq)]
pub struct IDBBlocked {
    pub old_version: i64,
    /// The requested version; None for deleteDatabase.
    pub new_version: Option<i64>,
}

/// The state of an open / deleteDatabase request
/// (mojom::IDBFactoryClient's callbacks).
#[derive(Clone, Debug, PartialEq)]
pub enum FactoryRequestState {
    /// Still in the connection queue. `blocked` is set while open
    /// connections to the database keep a version change from starting
    /// (IDBFactoryClient::Blocked); they were sent a version change
    /// ([`IDBFactoryBackend::TakeVersionChange`]).
    Pending { blocked: Option<IDBBlocked> },
    /// IDBFactoryClient::UpgradeNeeded: the connection and its running
    /// versionchange transaction, and the schema (version already the new
    /// one). The request stays pending until that transaction finishes.
    UpgradeNeeded {
        connection: ConnectionId,
        transaction: TransactionId,
        old_version: i64,
        new_version: i64,
        metadata: IDBDatabaseMetadata,
    },
    /// IDBFactoryClient::OpenSuccess.
    OpenSuccess {
        connection: ConnectionId,
        metadata: IDBDatabaseMetadata,
    },
    /// IDBFactoryClient::DeleteSuccess.
    DeleteSuccess { old_version: i64 },
    /// IDBFactoryClient::Error.
    Error(IDBError),
}

/// The browser side of IndexedDB for every storage key of the process.
///
/// Calls on a transaction require it to have started
/// ([`IDBFactoryBackend::TryStartTransaction`]); the renderer queues its
/// requests until then.
// Kept: embedder service (Chromium's out-of-process IndexedDB backend),
// impl in indexed_db (InMemoryIndexedDB) or the embedding.
pub trait IDBFactoryBackend: Send + Sync {
    // ---- mojom::IDBFactory ----

    /// IDBFactory::GetDatabaseInfo: the names and versions of the
    /// databases of `storage_key` (those with a version).
    fn DatabaseInfo(&self, storage_key: &str) -> Vec<(Vec<u16>, i64)>;
    /// IDBFactory::Open: queue an open of `name` at `version`
    /// ([`IDBDatabaseMetadata::NO_VERSION`]: the current one).
    fn Open(&self, storage_key: &str, name: &[u16], version: i64) -> FactoryRequestId;
    /// IDBFactory::DeleteDatabase: queue a deletion of `name`.
    fn DeleteDatabase(&self, storage_key: &str, name: &[u16]) -> FactoryRequestId;
    /// Advance the database's connection queue and report `request`'s
    /// state. A final state (success / error) is reported once.
    fn PollFactoryRequest(&self, request: FactoryRequestId) -> FactoryRequestState;
    /// The requesting context went away: drop a pending request.
    fn CancelFactoryRequest(&self, request: FactoryRequestId);

    // ---- mojom::IDBDatabase ----

    /// IDBDatabaseCallbacks::VersionChange pending for `connection`: the
    /// old version and the requested one (None for a deletion).
    fn TakeVersionChange(&self, connection: ConnectionId) -> Option<(i64, Option<i64>)>;
    /// IDBDatabase::Close: the connection's unfinished transactions abort.
    fn CloseConnection(&self, connection: ConnectionId);
    /// IDBDatabase::CreateTransaction.
    fn CreateTransaction(
        &self,
        connection: ConnectionId,
        scope: &[i64],
        mode: TransactionMode,
        durability: Durability,
    ) -> IDBResult<TransactionId>;

    // ---- mojom::IDBTransaction ----

    /// Whether `transaction` may run its requests now (no earlier
    /// overlapping transaction of the database writes; the lock manager).
    /// Once true it stays true.
    fn TryStartTransaction(&self, transaction: TransactionId) -> bool;
    /// IDBTransaction::Commit.
    fn Commit(&self, transaction: TransactionId) -> IDBResult<()>;
    /// IDBTransaction::Abort: undo the transaction's changes.
    fn Abort(&self, transaction: TransactionId);

    fn CreateObjectStore(
        &self,
        transaction: TransactionId,
        metadata: IDBObjectStoreMetadata,
    ) -> IDBResult<()>;
    fn DeleteObjectStore(&self, transaction: TransactionId, object_store_id: i64) -> IDBResult<()>;
    fn RenameObjectStore(
        &self,
        transaction: TransactionId,
        object_store_id: i64,
        name: &[u16],
    ) -> IDBResult<()>;
    fn CreateIndex(
        &self,
        transaction: TransactionId,
        object_store_id: i64,
        metadata: IDBIndexMetadata,
    ) -> IDBResult<()>;
    fn DeleteIndex(&self, transaction: TransactionId, object_store_id: i64, index_id: i64)
        -> IDBResult<()>;
    fn RenameIndex(
        &self,
        transaction: TransactionId,
        object_store_id: i64,
        index_id: i64,
        name: &[u16],
    ) -> IDBResult<()>;

    /// IDBTransaction::Put: the record's primary key (generated when
    /// `key` is None for an auto-increment store).
    fn Put(
        &self,
        transaction: TransactionId,
        object_store_id: i64,
        value: IDBValue,
        key: Option<IDBKey>,
        mode: PutMode,
        index_keys: Vec<IDBIndexKeys>,
    ) -> IDBResult<IDBKey>;
    /// IDBTransaction::SetIndexKeys (index population of createIndex).
    fn SetIndexKeys(
        &self,
        transaction: TransactionId,
        object_store_id: i64,
        primary_key: IDBKey,
        index_keys: IDBIndexKeys,
    ) -> IDBResult<()>;

    /// IDBDatabase::Get: the first record of `range` in `source`.
    fn Get(
        &self,
        transaction: TransactionId,
        source: IDBSource,
        range: &IDBKeyRange,
        key_only: bool,
    ) -> IDBResult<Option<IDBRecord>>;
    /// IDBDatabase::GetAll: up to `max_count` (0: all) records of `range`
    /// in `direction`.
    fn GetAll(
        &self,
        transaction: TransactionId,
        source: IDBSource,
        range: &IDBKeyRange,
        max_count: u32,
        direction: CursorDirection,
        key_only: bool,
    ) -> IDBResult<Vec<IDBRecord>>;
    /// IDBDatabase::Count.
    fn Count(&self, transaction: TransactionId, source: IDBSource, range: &IDBKeyRange)
        -> IDBResult<u32>;
    /// IDBDatabase::DeleteRange.
    fn DeleteRange(
        &self,
        transaction: TransactionId,
        object_store_id: i64,
        range: &IDBKeyRange,
    ) -> IDBResult<()>;
    /// IDBDatabase::Clear.
    fn Clear(&self, transaction: TransactionId, object_store_id: i64) -> IDBResult<()>;
    /// Every record of an object store (createIndex's IndexPopulator reads
    /// them through a cursor).
    fn AllRecords(&self, transaction: TransactionId, object_store_id: i64)
        -> IDBResult<Vec<IDBRecord>>;

    /// IDBDatabase::OpenCursor and mojom::IDBCursor::Continue / Advance:
    /// the record a cursor over `source` and `range` in `direction` moves
    /// to from `position`, None past the end.
    fn IterateCursor(
        &self,
        transaction: TransactionId,
        source: IDBSource,
        range: &IDBKeyRange,
        direction: CursorDirection,
        position: &CursorPosition,
        key_only: bool,
    ) -> IDBResult<Option<IDBRecord>>;
}
