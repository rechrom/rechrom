//! [`IndexedDBContext`], the [`IDBFactoryBackend`]: the process's
//! IndexedDB databases for every storage key.
//!
//! It stands in for Chromium's browser side (content/browser/indexed_db at
//! 6c1d401f): IndexedDBContextImpl and BucketContext (databases by storage
//! key), IndexedDBConnectionCoordinator (the connection queue of open /
//! deleteDatabase requests, version change notifications and blocked
//! requests), PartitionedLockManager (transaction scheduling), and
//! IndexedDBBackingStore (records, indexes, key generators).
//!
//! The live databases are held in memory; transactions change them in
//! place and keep an undo copy of what they change (the backing store
//! transaction's rollback). Two kinds of context:
//! - [`IndexedDBContext::new`]: in memory only, as Chromium's in-memory
//!   buckets of an off-the-record profile (BucketContext with
//!   `in_memory()`); databases live as long as the process.
//! - [`IndexedDBContext::OnDisk`]: each storage key's databases are read
//!   from the profile's IndexedDB directory when the storage key is first
//!   used, and every committed transaction's writes are appended to its
//!   database file as one write batch before the commit is reported
//!   (see the `backing_store` module).

use crate::backend::*;
use crate::backing_store::{BackingStore, JournalOp};
use crate::key::{IDBKey, MAX_GENERATED_KEY};
use crate::key_range::IDBKeyRange;
use crate::metadata::{IDBDatabaseMetadata, IDBIndexMetadata, IDBObjectStoreMetadata};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::ops::Bound;
use std::path::PathBuf;
use std::sync::Mutex;

/// One record of an object store and the index keys it was stored with.
#[derive(Clone)]
struct StoredRecord {
    value: IDBValue,
    index_keys: HashMap<i64, Vec<IDBKey>>,
}

/// One index's entries: index key -> primary keys.
#[derive(Clone, Default)]
struct IndexData {
    entries: BTreeMap<IDBKey, BTreeSet<IDBKey>>,
}

impl IndexData {
    fn Insert(&mut self, key: IDBKey, primary_key: IDBKey) {
        self.entries.entry(key).or_default().insert(primary_key);
    }
    fn Remove(&mut self, key: &IDBKey, primary_key: &IDBKey) {
        if let Some(primaries) = self.entries.get_mut(key) {
            primaries.remove(primary_key);
            if primaries.is_empty() {
                self.entries.remove(key);
            }
        }
    }
}

/// One object store's records, key generator and index entries.
#[derive(Clone)]
struct ObjectStoreData {
    records: BTreeMap<IDBKey, StoredRecord>,
    /// The key generator's current number (starts at 1).
    generator: f64,
    indexes: HashMap<i64, IndexData>,
}

impl Default for ObjectStoreData {
    fn default() -> Self {
        Self {
            records: BTreeMap::new(),
            generator: 1.0,
            indexes: HashMap::new(),
        }
    }
}

impl ObjectStoreData {
    fn RemoveRecord(&mut self, primary_key: &IDBKey) {
        let Some(record) = self.records.remove(primary_key) else {
            return;
        };
        for (index_id, keys) in &record.index_keys {
            if let Some(index) = self.indexes.get_mut(index_id) {
                for key in keys {
                    index.Remove(key, primary_key);
                }
            }
        }
    }
}

/// What a transaction restores when it aborts.
enum Rollback {
    None,
    /// A readwrite transaction: each store it wrote, as it was.
    Stores(HashMap<i64, ObjectStoreData>),
    /// A versionchange transaction: the whole database.
    Database {
        metadata: IDBDatabaseMetadata,
        stores: HashMap<i64, ObjectStoreData>,
    },
}

struct TransactionEntry {
    storage_key: StorageKey,
    name: Vec<u16>,
    connection: ConnectionId,
    scope: Vec<i64>,
    mode: TransactionMode,
    started: bool,
    rollback: Rollback,
    /// The open request whose upgrade this is.
    upgrade_request: Option<FactoryRequestId>,
    durability: Durability,
    /// The physical writes to commit (the backing store transaction's
    /// write batch); recorded only with a backing store.
    batch: Vec<JournalOp>,
}

/// Where a transaction's writes are recorded for its commit.
struct Journal<'a>(Option<&'a mut Vec<JournalOp>>);

impl Journal<'_> {
    fn Record(&mut self, op: impl FnOnce() -> JournalOp) {
        if let Some(batch) = self.0.as_mut() {
            batch.push(op());
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum FactoryRequestKind {
    Open { version: i64 },
    Delete,
}

enum FactoryRequestProgress {
    Queued,
    /// Waiting for open connections to close; they were sent a version
    /// change.
    Blocked(IDBBlocked),
    /// The upgrade transaction was created; report UpgradeNeeded once.
    UpgradeReady(FactoryRequestState),
    /// The upgrade transaction runs.
    Upgrading,
    Done(FactoryRequestState),
}

struct FactoryRequest {
    storage_key: StorageKey,
    name: Vec<u16>,
    kind: FactoryRequestKind,
    progress: FactoryRequestProgress,
}

struct ConnectionEntry {
    storage_key: StorageKey,
    name: Vec<u16>,
    version_change: Option<(i64, Option<i64>)>,
}

/// One database: schema, data, open connections, the connection queue and
/// the unfinished transactions in creation order.
#[derive(Default)]
struct Database {
    metadata: Option<IDBDatabaseMetadata>,
    stores: HashMap<i64, ObjectStoreData>,
    connections: Vec<ConnectionId>,
    queue: VecDeque<FactoryRequestId>,
    transactions: Vec<TransactionId>,
}

impl Database {
    fn Metadata(&mut self, name: &[u16]) -> &mut IDBDatabaseMetadata {
        self.metadata
            .get_or_insert_with(|| IDBDatabaseMetadata::new(name.to_vec()))
    }
    fn Version(&self) -> i64 {
        self.metadata
            .as_ref()
            .map_or(IDBDatabaseMetadata::DEFAULT_VERSION, |metadata| metadata.version)
    }
    fn IsUnused(&self) -> bool {
        self.connections.is_empty()
            && self.queue.is_empty()
            && self.transactions.is_empty()
            && self.Version() <= IDBDatabaseMetadata::DEFAULT_VERSION
    }
}

#[derive(Default)]
struct State {
    next_id: u64,
    databases: HashMap<StorageKey, HashMap<Vec<u16>, Database>>,
    requests: HashMap<FactoryRequestId, FactoryRequest>,
    connections: HashMap<ConnectionId, ConnectionEntry>,
    transactions: HashMap<TransactionId, TransactionEntry>,
    /// The profile's on-disk store; None for an in-memory context.
    backing: Option<BackingStore>,
    /// The storage keys whose databases were read from `backing`.
    loaded: HashSet<StorageKey>,
}

impl State {
    fn NextId(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

fn Unknown(message: &str) -> IDBError {
    IDBError::new(IDBException::UnknownError, message)
}

/// The process's IndexedDB (IndexedDBContextImpl of the profile's
/// StoragePartition).
#[derive(Default)]
pub struct IndexedDBContext {
    state: Mutex<State>,
}

impl IndexedDBContext {
    /// An in-memory context: nothing is written to disk.
    pub fn new() -> Self {
        Self::default()
    }

    /// A context over `directory`, the profile's IndexedDB directory
    /// (IndexedDBContextImpl's `data_path_`:
    /// `<profile>/IndexedDB`, storage::kIndexedDbDirectory). The directory
    /// is created with the first committed database.
    pub fn OnDisk(directory: PathBuf) -> Self {
        let context = Self::default();
        context.Lock().backing = Some(BackingStore::new(directory));
        context
    }

    fn Lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// BucketContext::InitBackingStore on first use of `storage_key`: replay
/// its databases from disk into memory.
fn EnsureLoaded(state: &mut State, storage_key: &str) {
    let Some(backing) = state.backing.as_mut() else {
        return;
    };
    if !state.loaded.insert(storage_key.to_owned()) {
        return;
    }
    for loaded in backing.LoadStorageKey(storage_key) {
        let mut database = Database::default();
        for batch in &loaded.batches {
            for op in batch {
                ApplyJournalOp(&mut database, op);
            }
        }
        if database.Version() <= IDBDatabaseMetadata::DEFAULT_VERSION {
            continue;
        }
        if loaded.needs_compaction {
            let snapshot = Snapshot(&database);
            if let Err(error) = backing.Compact(storage_key, &loaded.name, &snapshot) {
                eprintln!("rechrom-indexeddb-error\tcompact\t{error}");
            }
        }
        state
            .databases
            .entry(storage_key.to_owned())
            .or_default()
            .insert(loaded.name, database);
    }
}

/// Replay one committed write on a database read from disk.
fn ApplyJournalOp(database: &mut Database, op: &JournalOp) {
    match op {
        JournalOp::SetMetadata(metadata) => database.metadata = Some(metadata.clone()),
        JournalOp::CreateObjectStore(store) => {
            database.stores.insert(*store, ObjectStoreData::default());
        }
        JournalOp::DeleteObjectStore(store) => {
            database.stores.remove(store);
        }
        JournalOp::CreateIndex { store, index } => {
            database
                .stores
                .entry(*store)
                .or_default()
                .indexes
                .insert(*index, IndexData::default());
        }
        JournalOp::DeleteIndex { store, index } => {
            if let Some(data) = database.stores.get_mut(store) {
                data.indexes.remove(index);
                for record in data.records.values_mut() {
                    record.index_keys.remove(index);
                }
            }
        }
        JournalOp::PutRecord {
            store,
            key,
            value,
            index_keys,
        } => {
            let data = database.stores.entry(*store).or_default();
            data.RemoveRecord(key);
            let mut stored_keys = HashMap::new();
            for (index, keys) in index_keys {
                let entries = data.indexes.entry(*index).or_default();
                for index_key in keys {
                    entries.Insert(index_key.clone(), key.clone());
                }
                stored_keys.insert(*index, keys.clone());
            }
            data.records.insert(
                key.clone(),
                StoredRecord {
                    value: IDBValue {
                        bytes: value.clone(),
                    },
                    index_keys: stored_keys,
                },
            );
        }
        JournalOp::DeleteRecord { store, key } => {
            if let Some(data) = database.stores.get_mut(store) {
                data.RemoveRecord(key);
            }
        }
        JournalOp::ClearObjectStore(store) => {
            if let Some(data) = database.stores.get_mut(store) {
                data.records.clear();
                for index in data.indexes.values_mut() {
                    index.entries.clear();
                }
            }
        }
        JournalOp::SetIndexKeys {
            store,
            primary_key,
            index,
            keys,
        } => {
            let data = database.stores.entry(*store).or_default();
            let entries = data.indexes.entry(*index).or_default();
            for key in keys {
                entries.Insert(key.clone(), primary_key.clone());
            }
            if let Some(record) = data.records.get_mut(primary_key) {
                record.index_keys.insert(*index, keys.clone());
            }
        }
        JournalOp::SetKeyGenerator { store, value } => {
            database.stores.entry(*store).or_default().generator = *value;
        }
    }
}

/// A database's live state as one write batch (what a compaction writes).
fn Snapshot(database: &Database) -> Vec<JournalOp> {
    let mut ops = Vec::new();
    if let Some(metadata) = &database.metadata {
        ops.push(JournalOp::SetMetadata(metadata.clone()));
    }
    let mut store_ids: Vec<i64> = database.stores.keys().copied().collect();
    store_ids.sort_unstable();
    for store in store_ids {
        let data = &database.stores[&store];
        ops.push(JournalOp::CreateObjectStore(store));
        let mut index_ids: Vec<i64> = data.indexes.keys().copied().collect();
        index_ids.sort_unstable();
        for index in index_ids {
            ops.push(JournalOp::CreateIndex { store, index });
        }
        ops.push(JournalOp::SetKeyGenerator {
            store,
            value: data.generator,
        });
        for (key, record) in &data.records {
            ops.push(JournalOp::PutRecordOp(store, key, &record.value, &record.index_keys));
        }
    }
    ops
}

/// IDBTransaction::Commit's backing store half (TransactionImpl::
/// CommitPhaseOne / Two): write `id`'s batch as one record. A versionchange
/// transaction also writes the schema it leaves.
fn WriteCommit(state: &mut State, id: TransactionId) -> std::io::Result<()> {
    let State {
        databases,
        transactions,
        backing,
        ..
    } = state;
    let Some(backing) = backing.as_mut() else {
        return Ok(());
    };
    let Some(entry) = transactions.get_mut(&id) else {
        return Ok(());
    };
    let mut batch = std::mem::take(&mut entry.batch);
    let (storage_key, name, mode, durability) = (
        entry.storage_key.clone(),
        entry.name.clone(),
        entry.mode,
        entry.durability,
    );
    let Some(database) = databases
        .get(&storage_key)
        .and_then(|databases| databases.get(&name))
    else {
        return Ok(());
    };
    if mode == TransactionMode::VersionChange {
        if let Some(metadata) = &database.metadata {
            batch.push(JournalOp::SetMetadata(metadata.clone()));
        }
    }
    if batch.is_empty() {
        return Ok(());
    }
    // Strict durability syncs the write to disk (leveldb
    // WriteOptions::sync); Default and Relaxed hand it to the OS.
    backing.Commit(&storage_key, &name, &batch, durability == Durability::Strict)?;
    // Compact only while no other transaction holds uncommitted writes in
    // the live state (they would leak into the snapshot).
    let others_write = database.transactions.iter().any(|other| {
        *other != id
            && transactions
                .get(other)
                .is_some_and(|other| !matches!(other.rollback, Rollback::None))
    });
    if !others_write && backing.NeedsCompaction(&storage_key, &name) {
        if let Err(error) = backing.Compact(&storage_key, &name, &Snapshot(database)) {
            eprintln!("rechrom-indexeddb-error\tcompact\t{error}");
        }
    }
    Ok(())
}

/// Run the connection queue of database `name` of `storage_key`
/// (IndexedDBConnectionCoordinator::ProcessRequestQueue).
fn AdvanceQueue(state: &mut State, storage_key: &str, name: &[u16]) {
    loop {
        let Some(database) = state
            .databases
            .get_mut(storage_key)
            .and_then(|databases| databases.get_mut(name))
        else {
            return;
        };
        let Some(&head) = database.queue.front() else {
            break;
        };
        let Some(request) = state.requests.get(&head) else {
            database.queue.pop_front();
            continue;
        };
        match request.progress {
            FactoryRequestProgress::UpgradeReady(_) | FactoryRequestProgress::Upgrading => return,
            FactoryRequestProgress::Done(_) => {
                database.queue.pop_front();
                continue;
            }
            FactoryRequestProgress::Queued | FactoryRequestProgress::Blocked(_) => {}
        }
        let kind = request.kind;
        let old_version = database.Version();
        let new_version = match kind {
            FactoryRequestKind::Open { version } => {
                // OpenRequest::Perform (connection_coordinator.cc): no
                // version opens the current one, 1 for a new database.
                let requested = if version == IDBDatabaseMetadata::NO_VERSION {
                    old_version.max(1)
                } else {
                    version
                };
                if requested < old_version {
                    let error = IDBError::new(
                        IDBException::VersionError,
                        format!(
                            "The requested version ({requested}) is less than the existing version ({old_version})."
                        ),
                    );
                    database.queue.pop_front();
                    state.requests.get_mut(&head).unwrap().progress =
                        FactoryRequestProgress::Done(FactoryRequestState::Error(error));
                    continue;
                }
                if requested == old_version {
                    let connection = ConnectionId(state.NextId());
                    let database = state
                        .databases
                        .get_mut(storage_key)
                        .and_then(|databases| databases.get_mut(name))
                        .unwrap();
                    database.connections.push(connection);
                    let metadata = database.Metadata(name).clone();
                    database.queue.pop_front();
                    state.connections.insert(
                        connection,
                        ConnectionEntry {
                            storage_key: storage_key.to_owned(),
                            name: name.to_vec(),
                            version_change: None,
                        },
                    );
                    state.requests.get_mut(&head).unwrap().progress = FactoryRequestProgress::Done(
                        FactoryRequestState::OpenSuccess { connection, metadata },
                    );
                    continue;
                }
                Some(requested)
            }
            FactoryRequestKind::Delete => None,
        };
        // A version change (an upgrade or a deletion) waits for every other
        // connection to close; each is sent IDBDatabaseCallbacks::
        // VersionChange once and the request reports Blocked.
        if !database.connections.is_empty() {
            let blocked = IDBBlocked {
                old_version,
                new_version,
            };
            let first = !matches!(
                state.requests.get(&head).map(|request| &request.progress),
                Some(FactoryRequestProgress::Blocked(_))
            );
            if first {
                for connection in database.connections.clone() {
                    if let Some(entry) = state.connections.get_mut(&connection) {
                        entry.version_change = Some((old_version, new_version));
                    }
                }
            }
            state.requests.get_mut(&head).unwrap().progress =
                FactoryRequestProgress::Blocked(blocked);
            return;
        }
        match new_version {
            Some(new_version) => {
                // OpenRequest::StartUpgrade: the connection and its
                // versionchange transaction, which holds every lock.
                let connection = ConnectionId(state.NextId());
                let transaction = TransactionId(state.NextId());
                let database = state
                    .databases
                    .get_mut(storage_key)
                    .and_then(|databases| databases.get_mut(name))
                    .unwrap();
                let rollback = Rollback::Database {
                    metadata: database.Metadata(name).clone(),
                    stores: database.stores.clone(),
                };
                database.Metadata(name).version = new_version;
                let metadata = database.Metadata(name).clone();
                database.connections.push(connection);
                database.transactions.push(transaction);
                state.connections.insert(
                    connection,
                    ConnectionEntry {
                        storage_key: storage_key.to_owned(),
                        name: name.to_vec(),
                        version_change: None,
                    },
                );
                state.transactions.insert(
                    transaction,
                    TransactionEntry {
                        storage_key: storage_key.to_owned(),
                        name: name.to_vec(),
                        connection,
                        scope: Vec::new(),
                        mode: TransactionMode::VersionChange,
                        started: true,
                        rollback,
                        upgrade_request: Some(head),
                        // A versionchange transaction's commit is strict
                        // (OpenRequest::StartUpgrade, connection_coordinator.cc,
                        // gives its backing store transaction
                        // IDBTransactionDurability::Strict).
                        durability: Durability::Strict,
                        batch: Vec::new(),
                    },
                );
                state.requests.get_mut(&head).unwrap().progress =
                    FactoryRequestProgress::UpgradeReady(FactoryRequestState::UpgradeNeeded {
                        connection,
                        transaction,
                        old_version,
                        new_version,
                        metadata,
                    });
                return;
            }
            None => {
                // DeleteRequest::DoDelete: the database and its data go,
                // first from the backing store.
                if let Some(backing) = state.backing.as_mut() {
                    if let Err(error) = backing.DeleteDatabase(storage_key, name) {
                        state.databases.get_mut(storage_key).unwrap().get_mut(name).unwrap().queue.pop_front();
                        state.requests.get_mut(&head).unwrap().progress = FactoryRequestProgress::Done(
                            FactoryRequestState::Error(IDBError::new(
                                IDBException::UnknownError,
                                format!("Internal error deleting database: {error}"),
                            )),
                        );
                        continue;
                    }
                }
                let database = state
                    .databases
                    .get_mut(storage_key)
                    .and_then(|databases| databases.get_mut(name))
                    .unwrap();
                database.metadata = None;
                database.stores.clear();
                database.queue.pop_front();
                state.requests.get_mut(&head).unwrap().progress = FactoryRequestProgress::Done(
                    FactoryRequestState::DeleteSuccess {
                        old_version: old_version.max(0),
                    },
                );
                continue;
            }
        }
    }
    // An idle database without a version is not a database.
    if let Some(databases) = state.databases.get_mut(storage_key) {
        if databases.get(name).is_some_and(Database::IsUnused) {
            databases.remove(name);
        }
    }
}

/// Finish transaction `id` (commit or abort) in its database's records.
fn FinishTransaction(state: &mut State, id: TransactionId, committed: bool) {
    let Some(entry) = state.transactions.remove(&id) else {
        return;
    };
    let mut close_connection = None;
    if let Some(database) = state
        .databases
        .get_mut(&entry.storage_key)
        .and_then(|databases| databases.get_mut(&entry.name))
    {
        database.transactions.retain(|transaction| *transaction != id);
        if !committed {
            match entry.rollback {
                Rollback::None => {}
                Rollback::Stores(stores) => {
                    for (store_id, data) in stores {
                        database.stores.insert(store_id, data);
                    }
                }
                Rollback::Database { metadata, stores } => {
                    database.metadata = Some(metadata);
                    database.stores = stores;
                }
            }
        }
        if let Some(request) = entry.upgrade_request {
            // The open request ends with the upgrade (OpenRequest::
            // UpgradeTransactionFinished): success, or an AbortError and
            // the connection closed.
            if let Some(request) = state.requests.get_mut(&request) {
                request.progress = FactoryRequestProgress::Done(if committed {
                    FactoryRequestState::OpenSuccess {
                        connection: entry.connection,
                        metadata: database.Metadata(&entry.name).clone(),
                    }
                } else {
                    close_connection = Some(entry.connection);
                    FactoryRequestState::Error(IDBError::new(
                        IDBException::AbortError,
                        "Version change transaction was aborted in upgradeneeded event handler.",
                    ))
                });
            }
        }
    }
    if let Some(connection) = close_connection {
        CloseConnectionLocked(state, connection);
    }
    AdvanceQueue(state, &entry.storage_key.clone(), &entry.name.clone());
}

fn CloseConnectionLocked(state: &mut State, connection: ConnectionId) {
    let Some(entry) = state.connections.remove(&connection) else {
        return;
    };
    let unfinished: Vec<TransactionId> = state
        .transactions
        .iter()
        .filter(|(_, transaction)| transaction.connection == connection)
        .map(|(id, _)| *id)
        .collect();
    for transaction in unfinished {
        FinishTransaction(state, transaction, false);
    }
    if let Some(database) = state
        .databases
        .get_mut(&entry.storage_key)
        .and_then(|databases| databases.get_mut(&entry.name))
    {
        database.connections.retain(|open| *open != connection);
    }
    AdvanceQueue(state, &entry.storage_key, &entry.name);
}

/// Bounds of `range` for a map lookup.
fn LowerBound(range: &IDBKeyRange) -> Bound<&IDBKey> {
    match &range.lower {
        None => Bound::Unbounded,
        Some(key) if range.lower_open => Bound::Excluded(key),
        Some(key) => Bound::Included(key),
    }
}
fn UpperBound(range: &IDBKeyRange) -> Bound<&IDBKey> {
    match &range.upper {
        None => Bound::Unbounded,
        Some(key) if range.upper_open => Bound::Excluded(key),
        Some(key) => Bound::Included(key),
    }
}

/// An ordered source a cursor walks: an object store (each key its own
/// primary key) or an index (index key -> primary keys).
enum Entries<'a> {
    Store(&'a BTreeMap<IDBKey, StoredRecord>),
    Index(&'a BTreeMap<IDBKey, BTreeSet<IDBKey>>),
}

impl Entries<'_> {
    /// The smallest key within `lower`.
    fn NextKey(&self, lower: Bound<&IDBKey>) -> Option<IDBKey> {
        match self {
            Entries::Store(map) => map.range((lower, Bound::Unbounded)).next().map(|(k, _)| k.clone()),
            Entries::Index(map) => map.range((lower, Bound::Unbounded)).next().map(|(k, _)| k.clone()),
        }
    }
    /// The largest key within `upper`.
    fn PrevKey(&self, upper: Bound<&IDBKey>) -> Option<IDBKey> {
        match self {
            Entries::Store(map) => map
                .range((Bound::Unbounded, upper))
                .next_back()
                .map(|(k, _)| k.clone()),
            Entries::Index(map) => map
                .range((Bound::Unbounded, upper))
                .next_back()
                .map(|(k, _)| k.clone()),
        }
    }
    /// The primary keys of `key`, ascending.
    fn Primaries(&self, key: &IDBKey) -> Vec<IDBKey> {
        match self {
            Entries::Store(map) => map.get(key).map(|_| vec![key.clone()]).unwrap_or_default(),
            Entries::Index(map) => map
                .get(key)
                .map(|primaries| primaries.iter().cloned().collect())
                .unwrap_or_default(),
        }
    }
}

/// One cursor step (the backing store cursor's Continue / FirstSeek over
/// the spec's "iterate a cursor"): the entry `direction` reaches from
/// `from` (None: the range start), honouring a target key / primary key.
fn Step(
    entries: &Entries<'_>,
    range: &IDBKeyRange,
    direction: CursorDirection,
    from: Option<(&IDBKey, &IDBKey)>,
    target: Option<&IDBKey>,
    target_primary_key: Option<&IDBKey>,
) -> Option<(IDBKey, IDBKey)> {
    let unique = direction.IsUnique();
    if direction.IsForward() {
        let first_of = |key: IDBKey| -> Option<(IDBKey, IDBKey)> {
            let primary = entries.Primaries(&key).into_iter().next()?;
            Some((key, primary))
        };
        let mut found = match (from, target, target_primary_key) {
            (None, _, _) => entries.NextKey(LowerBound(range)).and_then(first_of),
            (Some(_), Some(target), Some(target_primary)) => {
                let at_target = entries
                    .Primaries(target)
                    .into_iter()
                    .find(|primary| primary >= target_primary)
                    .map(|primary| (target.clone(), primary));
                at_target.or_else(|| entries.NextKey(Bound::Excluded(target)).and_then(first_of))
            }
            (Some(_), Some(target), None) => entries.NextKey(Bound::Included(target)).and_then(first_of),
            (Some((key, primary)), None, _) => {
                let same_key = if unique {
                    None
                } else {
                    entries
                        .Primaries(key)
                        .into_iter()
                        .find(|candidate| candidate > primary)
                        .map(|candidate| (key.clone(), candidate))
                };
                same_key.or_else(|| entries.NextKey(Bound::Excluded(key)).and_then(first_of))
            }
        };
        if let Some((key, _)) = &found {
            if !range.IsAboveLower(key) {
                found = entries.NextKey(LowerBound(range)).and_then(first_of);
            }
        }
        found.filter(|(key, _)| range.IsBelowUpper(key))
    } else {
        // prev takes a key's last primary key; prevunique its first
        // (IndexedDB "iterate a cursor", prevunique).
        let pick = |key: IDBKey| -> Option<(IDBKey, IDBKey)> {
            let primaries = entries.Primaries(&key);
            let primary = if unique {
                primaries.into_iter().next()?
            } else {
                primaries.into_iter().next_back()?
            };
            Some((key, primary))
        };
        let mut found = match (from, target, target_primary_key) {
            (None, _, _) => entries.PrevKey(UpperBound(range)).and_then(pick),
            (Some(_), Some(target), Some(target_primary)) => {
                let at_target = entries
                    .Primaries(target)
                    .into_iter()
                    .rev()
                    .find(|primary| primary <= target_primary)
                    .map(|primary| (target.clone(), primary));
                at_target.or_else(|| entries.PrevKey(Bound::Excluded(target)).and_then(pick))
            }
            (Some(_), Some(target), None) => entries.PrevKey(Bound::Included(target)).and_then(pick),
            (Some((key, primary)), None, _) => {
                let same_key = if unique {
                    None
                } else {
                    entries
                        .Primaries(key)
                        .into_iter()
                        .rev()
                        .find(|candidate| candidate < primary)
                        .map(|candidate| (key.clone(), candidate))
                };
                same_key.or_else(|| entries.PrevKey(Bound::Excluded(key)).and_then(pick))
            }
        };
        if let Some((key, _)) = &found {
            if !range.IsBelowUpper(key) {
                found = entries.PrevKey(UpperBound(range)).and_then(pick);
            }
        }
        found.filter(|(key, _)| range.IsAboveLower(key))
    }
}

impl IndexedDBContext {
    /// Run a read on the started transaction `id`'s database.
    fn WithTransaction<R>(
        &self,
        id: TransactionId,
        operation: impl FnOnce(&mut Database) -> IDBResult<R>,
    ) -> IDBResult<R> {
        self.WithWriteTransaction(id, false, &[], |database, _| operation(database))
    }

    /// Run `operation` on the started transaction `id`'s database. With
    /// `write`, the transaction must be readwrite or versionchange; the
    /// stores in `undo` are copied into its rollback first, and the
    /// operation records its writes in the transaction's journal.
    fn WithWriteTransaction<R>(
        &self,
        id: TransactionId,
        write: bool,
        undo: &[i64],
        operation: impl FnOnce(&mut Database, &mut Journal<'_>) -> IDBResult<R>,
    ) -> IDBResult<R> {
        let mut guard = self.Lock();
        let State {
            databases,
            transactions,
            backing,
            ..
        } = &mut *guard;
        let persistent = backing.is_some();
        let entry = transactions
            .get_mut(&id)
            .ok_or_else(|| Unknown("Unknown transaction"))?;
        if !entry.started {
            return Err(Unknown("The transaction has not started"));
        }
        if write && entry.mode == TransactionMode::ReadOnly {
            return Err(IDBError::new(
                IDBException::UnknownError,
                "The transaction is read-only.",
            ));
        }
        let database = databases
            .get_mut(&entry.storage_key)
            .and_then(|databases| databases.get_mut(&entry.name))
            .ok_or_else(|| Unknown("Unknown database"))?;
        if write && entry.mode == TransactionMode::ReadWrite {
            if matches!(entry.rollback, Rollback::None) {
                entry.rollback = Rollback::Stores(HashMap::new());
            }
            if let Rollback::Stores(saved) = &mut entry.rollback {
                for store_id in undo {
                    if !saved.contains_key(store_id) {
                        saved.insert(
                            *store_id,
                            database.stores.get(store_id).cloned().unwrap_or_default(),
                        );
                    }
                }
            }
        }
        let mut journal = Journal(if write && persistent {
            Some(&mut entry.batch)
        } else {
            None
        });
        operation(database, &mut journal)
    }

    fn StoreMetadata(database: &Database, store_id: i64) -> IDBResult<IDBObjectStoreMetadata> {
        database
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.object_stores.get(&store_id))
            .cloned()
            .ok_or_else(|| IDBError::new(IDBException::NotFoundError, "Unknown object store"))
    }

    fn Record(store: &ObjectStoreData, key: IDBKey, primary_key: IDBKey, key_only: bool) -> IDBRecord {
        let value = if key_only {
            None
        } else {
            store.records.get(&primary_key).map(|record| record.value.clone())
        };
        IDBRecord {
            key,
            primary_key,
            value,
        }
    }

    /// The entries of `source` in `database`.
    fn Walk(
        database: &mut Database,
        source: IDBSource,
        range: &IDBKeyRange,
        direction: CursorDirection,
        mut from: Option<(IDBKey, IDBKey)>,
        max_count: u32,
        key_only: bool,
    ) -> IDBResult<Vec<IDBRecord>> {
        Self::StoreMetadata(database, source.object_store_id)?;
        let store = database.stores.entry(source.object_store_id).or_default();
        let entries = match source.index_id {
            None => Entries::Store(&store.records),
            Some(index_id) => Entries::Index(&store.indexes.entry(index_id).or_default().entries),
        };
        // Re-borrow immutably for the walk.
        let entries = match entries {
            Entries::Store(records) => Entries::Store(records),
            Entries::Index(index) => Entries::Index(index),
        };
        let mut found = Vec::new();
        while max_count == 0 || (found.len() as u32) < max_count {
            let next = Step(
                &entries,
                range,
                direction,
                from.as_ref().map(|(key, primary)| (key, primary)),
                None,
                None,
            );
            let Some((key, primary)) = next else {
                break;
            };
            found.push((key.clone(), primary.clone()));
            from = Some((key, primary));
        }
        drop(entries);
        let store = database.stores.get(&source.object_store_id).unwrap();
        Ok(found
            .into_iter()
            .map(|(key, primary)| Self::Record(store, key, primary, key_only))
            .collect())
    }
}

impl IDBFactoryBackend for IndexedDBContext {
    fn DatabaseInfo(&self, storage_key: &str) -> Vec<(Vec<u16>, i64)> {
        let mut state = self.Lock();
        EnsureLoaded(&mut state, storage_key);
        let mut info: Vec<(Vec<u16>, i64)> = state
            .databases
            .get(storage_key)
            .map(|databases| {
                databases
                    .iter()
                    .filter(|(_, database)| database.Version() > IDBDatabaseMetadata::DEFAULT_VERSION)
                    .map(|(name, database)| (name.clone(), database.Version()))
                    .collect()
            })
            .unwrap_or_default();
        info.sort();
        info
    }

    fn Open(&self, storage_key: &str, name: &[u16], version: i64) -> FactoryRequestId {
        self.Queue(storage_key, name, FactoryRequestKind::Open { version })
    }

    fn DeleteDatabase(&self, storage_key: &str, name: &[u16]) -> FactoryRequestId {
        self.Queue(storage_key, name, FactoryRequestKind::Delete)
    }

    fn PollFactoryRequest(&self, request: FactoryRequestId) -> FactoryRequestState {
        let mut guard = self.Lock();
        let state = &mut *guard;
        let Some((storage_key, name)) = state
            .requests
            .get(&request)
            .map(|entry| (entry.storage_key.clone(), entry.name.clone()))
        else {
            return FactoryRequestState::Error(Unknown("Unknown request"));
        };
        AdvanceQueue(state, &storage_key, &name);
        let entry = state.requests.get_mut(&request).unwrap();
        match std::mem::replace(&mut entry.progress, FactoryRequestProgress::Upgrading) {
            FactoryRequestProgress::Queued => {
                entry.progress = FactoryRequestProgress::Queued;
                FactoryRequestState::Pending { blocked: None }
            }
            FactoryRequestProgress::Blocked(blocked) => {
                entry.progress = FactoryRequestProgress::Blocked(blocked.clone());
                FactoryRequestState::Pending {
                    blocked: Some(blocked),
                }
            }
            FactoryRequestProgress::UpgradeReady(upgrade) => upgrade,
            FactoryRequestProgress::Upgrading => FactoryRequestState::Pending { blocked: None },
            FactoryRequestProgress::Done(done) => {
                state.requests.remove(&request);
                done
            }
        }
    }

    fn CancelFactoryRequest(&self, request: FactoryRequestId) {
        let mut guard = self.Lock();
        let state = &mut *guard;
        let Some(entry) = state.requests.remove(&request) else {
            return;
        };
        if let Some(database) = state
            .databases
            .get_mut(&entry.storage_key)
            .and_then(|databases| databases.get_mut(&entry.name))
        {
            database.queue.retain(|queued| *queued != request);
        }
        // A connection the request already got (open success not yet
        // delivered) closes with it.
        if let FactoryRequestProgress::Done(FactoryRequestState::OpenSuccess { connection, .. })
        | FactoryRequestProgress::UpgradeReady(FactoryRequestState::UpgradeNeeded {
            connection, ..
        }) = entry.progress
        {
            CloseConnectionLocked(state, connection);
        }
        AdvanceQueue(state, &entry.storage_key, &entry.name);
    }

    fn TakeVersionChange(&self, connection: ConnectionId) -> Option<(i64, Option<i64>)> {
        self.Lock()
            .connections
            .get_mut(&connection)
            .and_then(|entry| entry.version_change.take())
    }

    fn CloseConnection(&self, connection: ConnectionId) {
        CloseConnectionLocked(&mut self.Lock(), connection);
    }

    fn CreateTransaction(
        &self,
        connection: ConnectionId,
        scope: &[i64],
        mode: TransactionMode,
        durability: Durability,
    ) -> IDBResult<TransactionId> {
        let mut guard = self.Lock();
        let state = &mut *guard;
        let (storage_key, name) = state
            .connections
            .get(&connection)
            .map(|entry| (entry.storage_key.clone(), entry.name.clone()))
            .ok_or_else(|| IDBError::new(IDBException::InvalidStateError, "The database connection is closing."))?;
        let id = TransactionId(state.NextId());
        let database = state
            .databases
            .get_mut(&storage_key)
            .and_then(|databases| databases.get_mut(&name))
            .ok_or_else(|| Unknown("Unknown database"))?;
        database.transactions.push(id);
        state.transactions.insert(
            id,
            TransactionEntry {
                storage_key,
                name,
                connection,
                scope: scope.to_vec(),
                mode,
                started: false,
                rollback: Rollback::None,
                upgrade_request: None,
                durability,
                batch: Vec::new(),
            },
        );
        Ok(id)
    }

    fn TryStartTransaction(&self, transaction: TransactionId) -> bool {
        let mut guard = self.Lock();
        let state = &mut *guard;
        let Some(entry) = state.transactions.get(&transaction) else {
            return false;
        };
        if entry.started {
            return true;
        }
        let Some(database) = state
            .databases
            .get(&entry.storage_key)
            .and_then(|databases| databases.get(&entry.name))
        else {
            return false;
        };
        // PartitionedLockManager: an earlier unfinished transaction whose
        // scope overlaps blocks this one unless both only read.
        for earlier in &database.transactions {
            if *earlier == transaction {
                break;
            }
            let Some(other) = state.transactions.get(earlier) else {
                continue;
            };
            let overlaps = other.mode == TransactionMode::VersionChange
                || entry.mode == TransactionMode::VersionChange
                || other.scope.iter().any(|store| entry.scope.contains(store));
            let both_read =
                other.mode == TransactionMode::ReadOnly && entry.mode == TransactionMode::ReadOnly;
            if overlaps && !both_read {
                return false;
            }
        }
        state.transactions.get_mut(&transaction).unwrap().started = true;
        true
    }

    fn Commit(&self, transaction: TransactionId) -> IDBResult<()> {
        let mut guard = self.Lock();
        if !guard.transactions.contains_key(&transaction) {
            return Err(Unknown("Unknown transaction"));
        }
        // The writes reach the backing store before the commit is
        // reported; a failed write aborts the transaction (TransactionImpl::
        // Commit's error path: "Internal error committing transaction.").
        if let Err(error) = WriteCommit(&mut guard, transaction) {
            eprintln!("rechrom-indexeddb-error\tcommit\t{error}");
            FinishTransaction(&mut guard, transaction, false);
            return Err(IDBError::new(
                IDBException::UnknownError,
                "Internal error committing transaction.",
            ));
        }
        FinishTransaction(&mut guard, transaction, true);
        Ok(())
    }

    fn Abort(&self, transaction: TransactionId) {
        FinishTransaction(&mut self.Lock(), transaction, false);
    }

    fn CreateObjectStore(&self, transaction: TransactionId, metadata: IDBObjectStoreMetadata) -> IDBResult<()> {
        self.WithWriteTransaction(transaction, true, &[], |database, journal| {
            let id = metadata.id;
            let name = database.metadata.as_ref().map(|metadata| metadata.name.clone()).unwrap_or_default();
            let schema = database.Metadata(&name);
            schema.max_object_store_id = schema.max_object_store_id.max(id);
            schema.object_stores.insert(id, metadata);
            database.stores.insert(id, ObjectStoreData::default());
            journal.Record(|| JournalOp::CreateObjectStore(id));
            Ok(())
        })
    }

    fn DeleteObjectStore(&self, transaction: TransactionId, object_store_id: i64) -> IDBResult<()> {
        self.WithWriteTransaction(transaction, true, &[], |database, journal| {
            if let Some(metadata) = database.metadata.as_mut() {
                metadata.object_stores.remove(&object_store_id);
            }
            database.stores.remove(&object_store_id);
            journal.Record(|| JournalOp::DeleteObjectStore(object_store_id));
            Ok(())
        })
    }

    fn RenameObjectStore(&self, transaction: TransactionId, object_store_id: i64, name: &[u16]) -> IDBResult<()> {
        // Schema only: the versionchange commit writes the metadata.
        self.WithWriteTransaction(transaction, true, &[], |database, _| {
            let store = database
                .metadata
                .as_mut()
                .and_then(|metadata| metadata.object_stores.get_mut(&object_store_id))
                .ok_or_else(|| IDBError::new(IDBException::NotFoundError, "Unknown object store"))?;
            store.name = name.to_vec();
            Ok(())
        })
    }

    fn CreateIndex(&self, transaction: TransactionId, object_store_id: i64, metadata: IDBIndexMetadata) -> IDBResult<()> {
        self.WithWriteTransaction(transaction, true, &[], |database, journal| {
            let store = database
                .metadata
                .as_mut()
                .and_then(|schema| schema.object_stores.get_mut(&object_store_id))
                .ok_or_else(|| IDBError::new(IDBException::NotFoundError, "Unknown object store"))?;
            store.max_index_id = store.max_index_id.max(metadata.id);
            let index_id = metadata.id;
            store.indexes.insert(index_id, metadata);
            database
                .stores
                .entry(object_store_id)
                .or_default()
                .indexes
                .insert(index_id, IndexData::default());
            journal.Record(|| JournalOp::CreateIndex {
                store: object_store_id,
                index: index_id,
            });
            Ok(())
        })
    }

    fn DeleteIndex(&self, transaction: TransactionId, object_store_id: i64, index_id: i64) -> IDBResult<()> {
        self.WithWriteTransaction(transaction, true, &[], |database, journal| {
            if let Some(store) = database
                .metadata
                .as_mut()
                .and_then(|schema| schema.object_stores.get_mut(&object_store_id))
            {
                store.indexes.remove(&index_id);
            }
            if let Some(data) = database.stores.get_mut(&object_store_id) {
                data.indexes.remove(&index_id);
                for record in data.records.values_mut() {
                    record.index_keys.remove(&index_id);
                }
            }
            journal.Record(|| JournalOp::DeleteIndex {
                store: object_store_id,
                index: index_id,
            });
            Ok(())
        })
    }

    fn RenameIndex(&self, transaction: TransactionId, object_store_id: i64, index_id: i64, name: &[u16]) -> IDBResult<()> {
        self.WithWriteTransaction(transaction, true, &[], |database, _| {
            let index = database
                .metadata
                .as_mut()
                .and_then(|schema| schema.object_stores.get_mut(&object_store_id))
                .and_then(|store| store.indexes.get_mut(&index_id))
                .ok_or_else(|| IDBError::new(IDBException::NotFoundError, "Unknown index"))?;
            index.name = name.to_vec();
            Ok(())
        })
    }

    fn Put(
        &self,
        transaction: TransactionId,
        object_store_id: i64,
        value: IDBValue,
        key: Option<IDBKey>,
        mode: PutMode,
        index_keys: Vec<IDBIndexKeys>,
    ) -> IDBResult<IDBKey> {
        self.WithWriteTransaction(transaction, true, &[object_store_id], |database, journal| {
            let metadata = Self::StoreMetadata(database, object_store_id)?;
            let store = database.stores.entry(object_store_id).or_default();
            // IndexedDBBackingStore::PutRecord with the key generator
            // (database.cc PutOperation).
            let primary_key = match key {
                Some(key) => key,
                None => {
                    if !metadata.auto_increment {
                        return Err(IDBError::new(
                            IDBException::DataError,
                            "The object store uses out-of-line keys and has no key generator and the key parameter was not provided.",
                        ));
                    }
                    if store.generator > MAX_GENERATED_KEY {
                        return Err(IDBError::new(
                            IDBException::ConstraintError,
                            "Key generator has reached its maximum value.",
                        ));
                    }
                    IDBKey::Number(store.generator)
                }
            };
            if mode == PutMode::AddOnly && store.records.contains_key(&primary_key) {
                return Err(IDBError::new(
                    IDBException::ConstraintError,
                    "Key already exists in the object store.",
                ));
            }
            // Unique indexes (IndexWriter::VerifyIndexKeys).
            for index_keys in &index_keys {
                let Some(index) = metadata.indexes.get(&index_keys.index_id) else {
                    continue;
                };
                if !index.unique {
                    continue;
                }
                let entries = store.indexes.entry(index_keys.index_id).or_default();
                for index_key in &index_keys.keys {
                    let taken = entries
                        .entries
                        .get(index_key)
                        .is_some_and(|primaries| primaries.iter().any(|other| other != &primary_key));
                    if taken {
                        return Err(IDBError::new(
                            IDBException::ConstraintError,
                            format!(
                                "Unable to add key to index '{}': at least one key does not satisfy the uniqueness requirements.",
                                String::from_utf16_lossy(&index.name)
                            ),
                        ));
                    }
                }
            }
            store.RemoveRecord(&primary_key);
            let mut stored_keys = HashMap::new();
            for index_keys in index_keys {
                let entries = store.indexes.entry(index_keys.index_id).or_default();
                for index_key in &index_keys.keys {
                    entries.Insert(index_key.clone(), primary_key.clone());
                }
                stored_keys.insert(index_keys.index_id, index_keys.keys);
            }
            store.records.insert(
                primary_key.clone(),
                StoredRecord {
                    value,
                    index_keys: stored_keys,
                },
            );
            // The key generator follows the largest numeric key (spec
            // "possibly update the key generator").
            if metadata.auto_increment {
                match &primary_key {
                    IDBKey::Number(number) if *number >= store.generator => {
                        store.generator = (number.floor() + 1.0).min(MAX_GENERATED_KEY + 1.0);
                    }
                    _ => {}
                }
            }
            journal.Record(|| {
                let record = &store.records[&primary_key];
                JournalOp::PutRecordOp(object_store_id, &primary_key, &record.value, &record.index_keys)
            });
            if metadata.auto_increment {
                let generator = store.generator;
                journal.Record(|| JournalOp::SetKeyGenerator {
                    store: object_store_id,
                    value: generator,
                });
            }
            Ok(primary_key)
        })
    }

    fn SetIndexKeys(
        &self,
        transaction: TransactionId,
        object_store_id: i64,
        primary_key: IDBKey,
        index_keys: IDBIndexKeys,
    ) -> IDBResult<()> {
        self.WithWriteTransaction(transaction, true, &[object_store_id], |database, journal| {
            let metadata = Self::StoreMetadata(database, object_store_id)?;
            let index = metadata
                .indexes
                .get(&index_keys.index_id)
                .cloned()
                .ok_or_else(|| IDBError::new(IDBException::NotFoundError, "Unknown index"))?;
            let store = database.stores.entry(object_store_id).or_default();
            let entries = store.indexes.entry(index_keys.index_id).or_default();
            if index.unique {
                for key in &index_keys.keys {
                    if entries
                        .entries
                        .get(key)
                        .is_some_and(|primaries| primaries.iter().any(|other| other != &primary_key))
                    {
                        return Err(IDBError::new(
                            IDBException::ConstraintError,
                            format!(
                                "Unable to add key to index '{}': at least one key does not satisfy the uniqueness requirements.",
                                String::from_utf16_lossy(&index.name)
                            ),
                        ));
                    }
                }
            }
            for key in &index_keys.keys {
                entries.Insert(key.clone(), primary_key.clone());
            }
            journal.Record(|| JournalOp::SetIndexKeys {
                store: object_store_id,
                primary_key: primary_key.clone(),
                index: index_keys.index_id,
                keys: index_keys.keys.clone(),
            });
            if let Some(record) = store.records.get_mut(&primary_key) {
                record.index_keys.insert(index_keys.index_id, index_keys.keys);
            }
            Ok(())
        })
    }

    fn Get(
        &self,
        transaction: TransactionId,
        source: IDBSource,
        range: &IDBKeyRange,
        key_only: bool,
    ) -> IDBResult<Option<IDBRecord>> {
        self.WithTransaction(transaction, |database| {
            Ok(Self::Walk(database, source, range, CursorDirection::Next, None, 1, key_only)?
                .into_iter()
                .next())
        })
    }

    fn GetAll(
        &self,
        transaction: TransactionId,
        source: IDBSource,
        range: &IDBKeyRange,
        max_count: u32,
        direction: CursorDirection,
        key_only: bool,
    ) -> IDBResult<Vec<IDBRecord>> {
        self.WithTransaction(transaction, |database| {
            Self::Walk(database, source, range, direction, None, max_count, key_only)
        })
    }

    fn Count(&self, transaction: TransactionId, source: IDBSource, range: &IDBKeyRange) -> IDBResult<u32> {
        self.WithTransaction(transaction, |database| {
            Self::StoreMetadata(database, source.object_store_id)?;
            let store = database.stores.entry(source.object_store_id).or_default();
            let count = match source.index_id {
                None => store
                    .records
                    .range((LowerBound(range), UpperBound(range)))
                    .count(),
                Some(index_id) => store
                    .indexes
                    .entry(index_id)
                    .or_default()
                    .entries
                    .range((LowerBound(range), UpperBound(range)))
                    .map(|(_, primaries)| primaries.len())
                    .sum(),
            };
            Ok(count as u32)
        })
    }

    fn DeleteRange(&self, transaction: TransactionId, object_store_id: i64, range: &IDBKeyRange) -> IDBResult<()> {
        self.WithWriteTransaction(transaction, true, &[object_store_id], |database, journal| {
            Self::StoreMetadata(database, object_store_id)?;
            let store = database.stores.entry(object_store_id).or_default();
            let keys: Vec<IDBKey> = store
                .records
                .range((LowerBound(range), UpperBound(range)))
                .map(|(key, _)| key.clone())
                .collect();
            for key in keys {
                store.RemoveRecord(&key);
                journal.Record(|| JournalOp::DeleteRecord {
                    store: object_store_id,
                    key,
                });
            }
            Ok(())
        })
    }

    fn Clear(&self, transaction: TransactionId, object_store_id: i64) -> IDBResult<()> {
        self.WithWriteTransaction(transaction, true, &[object_store_id], |database, journal| {
            Self::StoreMetadata(database, object_store_id)?;
            let store = database.stores.entry(object_store_id).or_default();
            store.records.clear();
            for index in store.indexes.values_mut() {
                index.entries.clear();
            }
            journal.Record(|| JournalOp::ClearObjectStore(object_store_id));
            Ok(())
        })
    }

    fn AllRecords(&self, transaction: TransactionId, object_store_id: i64) -> IDBResult<Vec<IDBRecord>> {
        self.WithTransaction(transaction, |database| {
            Self::StoreMetadata(database, object_store_id)?;
            let store = database.stores.entry(object_store_id).or_default();
            Ok(store
                .records
                .iter()
                .map(|(key, record)| IDBRecord {
                    key: key.clone(),
                    primary_key: key.clone(),
                    value: Some(record.value.clone()),
                })
                .collect())
        })
    }

    fn IterateCursor(
        &self,
        transaction: TransactionId,
        source: IDBSource,
        range: &IDBKeyRange,
        direction: CursorDirection,
        position: &CursorPosition,
        key_only: bool,
    ) -> IDBResult<Option<IDBRecord>> {
        self.WithTransaction(transaction, |database| {
            Self::StoreMetadata(database, source.object_store_id)?;
            let store = database.stores.entry(source.object_store_id).or_default();
            if let Some(index_id) = source.index_id {
                store.indexes.entry(index_id).or_default();
            }
            let store = database.stores.get(&source.object_store_id).unwrap();
            let entries = match source.index_id {
                None => Entries::Store(&store.records),
                Some(index_id) => Entries::Index(&store.indexes.get(&index_id).unwrap().entries),
            };
            let found = match position {
                CursorPosition::Start => Step(&entries, range, direction, None, None, None),
                CursorPosition::After {
                    current_key,
                    current_primary_key,
                    target,
                    target_primary_key,
                    count,
                } => {
                    let mut at = (current_key.clone(), current_primary_key.clone());
                    let mut found = None;
                    for step in 0..(*count).max(1) {
                        let (target, target_primary) = if step == 0 {
                            (target.as_ref(), target_primary_key.as_ref())
                        } else {
                            (None, None)
                        };
                        let next = Step(&entries, range, direction, Some((&at.0, &at.1)), target, target_primary);
                        match next {
                            Some(next) => {
                                at = next.clone();
                                found = Some(next);
                            }
                            None => {
                                found = None;
                                break;
                            }
                        }
                    }
                    found
                }
            };
            Ok(found.map(|(key, primary)| Self::Record(store, key, primary, key_only)))
        })
    }
}

impl IndexedDBContext {
    fn Queue(&self, storage_key: &str, name: &[u16], kind: FactoryRequestKind) -> FactoryRequestId {
        let mut guard = self.Lock();
        let state = &mut *guard;
        EnsureLoaded(state, storage_key);
        let id = FactoryRequestId(state.NextId());
        state.requests.insert(
            id,
            FactoryRequest {
                storage_key: storage_key.to_owned(),
                name: name.to_vec(),
                kind,
                progress: FactoryRequestProgress::Queued,
            },
        );
        state
            .databases
            .entry(storage_key.to_owned())
            .or_default()
            .entry(name.to_vec())
            .or_default()
            .queue
            .push_back(id);
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn value(bytes: &[u8]) -> IDBValue {
        IDBValue {
            bytes: Arc::from(bytes),
        }
    }

    #[test]
    fn upgrade_put_get_and_cursor() {
        let db = IndexedDBContext::new();
        let request = db.Open("https://a.test", &units("db"), 1);
        let FactoryRequestState::UpgradeNeeded {
            connection,
            transaction,
            old_version,
            ..
        } = db.PollFactoryRequest(request)
        else {
            panic!("upgrade");
        };
        assert_eq!(old_version, 0);
        let mut store = IDBObjectStoreMetadata::new(1, units("s"), crate::IDBKeyPath::Null, true);
        store.max_index_id = 0;
        db.CreateObjectStore(transaction, store).unwrap();
        let key = db
            .Put(transaction, 1, value(b"a"), None, PutMode::AddOrUpdate, Vec::new())
            .unwrap();
        assert_eq!(key, IDBKey::Number(1.0));
        db.Put(transaction, 1, value(b"b"), None, PutMode::AddOrUpdate, Vec::new())
            .unwrap();
        db.Commit(transaction).unwrap();
        let FactoryRequestState::OpenSuccess { metadata, .. } = db.PollFactoryRequest(request) else {
            panic!("success");
        };
        assert_eq!(metadata.version, 1);
        let readonly = db
            .CreateTransaction(connection, &[1], TransactionMode::ReadOnly, Durability::Default)
            .unwrap();
        assert!(db.TryStartTransaction(readonly));
        let source = IDBSource {
            object_store_id: 1,
            index_id: None,
        };
        let range = IDBKeyRange::Unbounded();
        let first = db
            .IterateCursor(readonly, source, &range, CursorDirection::Prev, &CursorPosition::Start, false)
            .unwrap()
            .unwrap();
        assert_eq!(first.primary_key, IDBKey::Number(2.0));
        assert_eq!(db.Count(readonly, source, &range).unwrap(), 2);
        db.Commit(readonly).unwrap();
        assert_eq!(db.DatabaseInfo("https://a.test"), vec![(units("db"), 1)]);
    }

    #[test]
    fn aborted_readwrite_restores_records() {
        let db = IndexedDBContext::new();
        let request = db.Open("k", &units("db"), 1);
        let FactoryRequestState::UpgradeNeeded {
            connection,
            transaction,
            ..
        } = db.PollFactoryRequest(request)
        else {
            panic!("upgrade");
        };
        db.CreateObjectStore(
            transaction,
            IDBObjectStoreMetadata::new(1, units("s"), crate::IDBKeyPath::Null, false),
        )
        .unwrap();
        db.Commit(transaction).unwrap();
        db.PollFactoryRequest(request);
        let write = db
            .CreateTransaction(connection, &[1], TransactionMode::ReadWrite, Durability::Default)
            .unwrap();
        let later = db
            .CreateTransaction(connection, &[1], TransactionMode::ReadOnly, Durability::Default)
            .unwrap();
        assert!(db.TryStartTransaction(write));
        assert!(!db.TryStartTransaction(later));
        db.Put(write, 1, value(b"x"), Some(IDBKey::Number(3.0)), PutMode::AddOnly, Vec::new())
            .unwrap();
        db.Abort(write);
        assert!(db.TryStartTransaction(later));
        let source = IDBSource {
            object_store_id: 1,
            index_id: None,
        };
        assert_eq!(db.Count(later, source, &IDBKeyRange::Unbounded()).unwrap(), 0);
    }

    #[test]
    fn on_disk_context_keeps_committed_transactions_only() {
        let directory = std::env::temp_dir().join(format!(
            "rechrom-indexeddb-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        let source = IDBSource {
            object_store_id: 1,
            index_id: None,
        };
        {
            let db = IndexedDBContext::OnDisk(directory.clone());
            let request = db.Open("https://a.test", &units("db"), 1);
            let FactoryRequestState::UpgradeNeeded {
                connection,
                transaction,
                ..
            } = db.PollFactoryRequest(request)
            else {
                panic!("upgrade");
            };
            db.CreateObjectStore(
                transaction,
                IDBObjectStoreMetadata::new(1, units("s"), crate::IDBKeyPath::Null, true),
            )
            .unwrap();
            db.Put(transaction, 1, value(b"a"), None, PutMode::AddOrUpdate, Vec::new())
                .unwrap();
            db.Commit(transaction).unwrap();
            db.PollFactoryRequest(request);
            let committed = db
                .CreateTransaction(connection, &[1], TransactionMode::ReadWrite, Durability::Strict)
                .unwrap();
            assert!(db.TryStartTransaction(committed));
            db.Put(committed, 1, value(b"b"), None, PutMode::AddOrUpdate, Vec::new())
                .unwrap();
            db.Commit(committed).unwrap();
            let aborted = db
                .CreateTransaction(connection, &[1], TransactionMode::ReadWrite, Durability::Default)
                .unwrap();
            assert!(db.TryStartTransaction(aborted));
            db.Put(aborted, 1, value(b"c"), None, PutMode::AddOrUpdate, Vec::new())
                .unwrap();
            db.Abort(aborted);
            db.CloseConnection(connection);
        }
        let db = IndexedDBContext::OnDisk(directory.clone());
        assert_eq!(db.DatabaseInfo("https://a.test"), vec![(units("db"), 1)]);
        let request = db.Open("https://a.test", &units("db"), IDBDatabaseMetadata::NO_VERSION);
        let FactoryRequestState::OpenSuccess { connection, metadata } = db.PollFactoryRequest(request) else {
            panic!("open");
        };
        assert!(metadata.object_stores[&1].auto_increment);
        let read = db
            .CreateTransaction(connection, &[1], TransactionMode::ReadWrite, Durability::Default)
            .unwrap();
        assert!(db.TryStartTransaction(read));
        let records = db
            .GetAll(read, source, &IDBKeyRange::Unbounded(), 0, CursorDirection::Next, false)
            .unwrap();
        let values: Vec<&[u8]> = records
            .iter()
            .map(|record| &*record.value.as_ref().unwrap().bytes)
            .collect();
        assert_eq!(values, vec![&b"a"[..], &b"b"[..]]);
        // The key generator survived: the next generated key follows 2.
        let key = db
            .Put(read, 1, value(b"d"), None, PutMode::AddOrUpdate, Vec::new())
            .unwrap();
        assert_eq!(key, IDBKey::Number(3.0));
        db.Abort(read);
        // deleteDatabase removes the file.
        db.CloseConnection(connection);
        let delete = db.DeleteDatabase("https://a.test", &units("db"));
        assert!(matches!(db.PollFactoryRequest(delete), FactoryRequestState::DeleteSuccess { .. }));
        drop(db);
        let db = IndexedDBContext::OnDisk(directory.clone());
        assert!(db.DatabaseInfo("https://a.test").is_empty());
        let _ = std::fs::remove_dir_all(&directory);
    }
}
