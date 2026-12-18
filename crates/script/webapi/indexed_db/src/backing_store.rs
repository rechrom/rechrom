//! The on-disk backing store of [`crate::IndexedDBContext`]: Chromium's
//! IndexedDBBackingStore (content/browser/indexed_db/instance/
//! backing_store.h at 6c1d401f) for a profile's IndexedDB directory.
//!
//! Layout. Chromium's SQLite backing store (instance/sqlite/, selected by
//! BucketContext::InitBackingStore when GetSqliteRolloutStage says so;
//! bucket_context.cc) keeps one directory per storage key and one store
//! file per database:
//!
//! ```text
//! <user-data-dir>/Default/IndexedDB/<origin identifier>/<database file>
//! ```
//!
//! - the origin directory is `storage::GetIdentifierFromOrigin`
//!   (file_path_util.cc GetSqliteDbDirectory: `https_example.com_0`);
//! - the database file is `DatabaseNameToFileName` (file_path_util.cc):
//!   `"0"` for the empty name, else the unpadded Base32 of the SHA-256 of
//!   the name's UTF-16 code units (safe on case-insensitive file systems).
//!
//! At the pinned revision the default rollout stage is still
//! `kUseLevelDbOnly` (bucket_context.cc kIdbSqliteOnDiskRolloutStage), so
//! on disk Chromium writes a LevelDB per origin. Rechrom mirrors the newer
//! SQLite layout (one store per database), with LevelDB's storage idea
//! underneath: each database file is a write-ahead log of committed write
//! batches (leveldb::WriteBatch, one per committed transaction:
//! TransactionImpl::CommitPhaseOne / leveldb's `Write(options, batch)`),
//! compacted into one snapshot batch once the log outgrows its live data
//! (LevelDB's compaction). The whole database is replayed into memory when
//! its storage key is first used; reads are served from memory.
//!
//! File format: the magic [`MAGIC`], then records `[u32 length][u32 CRC-32
//! of payload][payload]` (little-endian). The first record is the header
//! (storage key and database name); every other record is one write batch.
//! A record is written with one `write_all` and only counts once complete
//! and checksummed, so a crash mid-write loses only that uncommitted batch:
//! loading stops at the first torn or corrupt record and truncates it
//! away (leveldb::log::Reader's tail handling). A failed append is cut off
//! before the next one.

use crate::backend::{IDBValue, StorageKey};
use crate::key::IDBKey;
use crate::key_path::IDBKeyPath;
use crate::metadata::{IDBDatabaseMetadata, IDBIndexMetadata, IDBObjectStoreMetadata};
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The first bytes of every database file.
pub(crate) const MAGIC: &[u8; 8] = b"RCIDB\x00\x00\x01";

/// A record larger than this is corrupt, not data.
const MAX_RECORD_BYTES: u32 = 1 << 30;

/// The log is compacted once it is larger than this and at least twice
/// its last snapshot.
const COMPACTION_MIN_BYTES: u64 = 4 << 20;

const RECORD_HEADER: u8 = 0;
const RECORD_BATCH: u8 = 1;

/// One physical change of a write batch: the records, index entries and
/// schema a transaction wrote, replayed in order on load. Each op is
/// idempotent over the database it is applied to.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum JournalOp {
    /// The whole schema (end of a versionchange transaction, and the head
    /// of a snapshot).
    SetMetadata(IDBDatabaseMetadata),
    /// A new, empty object store's data.
    CreateObjectStore(i64),
    DeleteObjectStore(i64),
    /// A new, empty index's entries.
    CreateIndex { store: i64, index: i64 },
    DeleteIndex { store: i64, index: i64 },
    /// A record and its index keys, replacing any record with the key.
    PutRecord {
        store: i64,
        key: IDBKey,
        value: Arc<[u8]>,
        index_keys: Vec<(i64, Vec<IDBKey>)>,
    },
    DeleteRecord { store: i64, key: IDBKey },
    ClearObjectStore(i64),
    /// Index population (IDBTransaction::SetIndexKeys).
    SetIndexKeys {
        store: i64,
        primary_key: IDBKey,
        index: i64,
        keys: Vec<IDBKey>,
    },
    /// The key generator's current number.
    SetKeyGenerator { store: i64, value: f64 },
}

impl JournalOp {
    pub(crate) fn PutRecordOp(
        store: i64,
        key: &IDBKey,
        value: &IDBValue,
        index_keys: &HashMap<i64, Vec<IDBKey>>,
    ) -> Self {
        let mut index_keys: Vec<(i64, Vec<IDBKey>)> = index_keys
            .iter()
            .map(|(index, keys)| (*index, keys.clone()))
            .collect();
        index_keys.sort_by_key(|(index, _)| *index);
        JournalOp::PutRecord {
            store,
            key: key.clone(),
            value: value.bytes.clone(),
            index_keys,
        }
    }
}

// ---- Coding (indexed_db_leveldb_coding.cc's role, in a simpler format) ----

struct Encoder {
    bytes: Vec<u8>,
}

impl Encoder {
    fn U8(&mut self, value: u8) {
        self.bytes.push(value);
    }
    fn U32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }
    fn I64(&mut self, value: i64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }
    fn F64(&mut self, value: f64) {
        self.bytes.extend_from_slice(&value.to_bits().to_le_bytes());
    }
    fn Bool(&mut self, value: bool) {
        self.U8(value as u8);
    }
    fn Bytes(&mut self, value: &[u8]) {
        self.U32(value.len() as u32);
        self.bytes.extend_from_slice(value);
    }
    fn Units(&mut self, value: &[u16]) {
        self.U32(value.len() as u32);
        for unit in value {
            self.bytes.extend_from_slice(&unit.to_le_bytes());
        }
    }
    fn Key(&mut self, key: &IDBKey) {
        match key {
            IDBKey::Number(number) => {
                self.U8(1);
                self.F64(*number);
            }
            IDBKey::Date(date) => {
                self.U8(2);
                self.F64(*date);
            }
            IDBKey::String(units) => {
                self.U8(3);
                self.Units(units);
            }
            IDBKey::Binary(bytes) => {
                self.U8(4);
                self.Bytes(bytes);
            }
            IDBKey::Array(items) => {
                self.U8(5);
                self.U32(items.len() as u32);
                for item in items {
                    self.Key(item);
                }
            }
        }
    }
    fn Keys(&mut self, keys: &[IDBKey]) {
        self.U32(keys.len() as u32);
        for key in keys {
            self.Key(key);
        }
    }
    fn KeyPath(&mut self, path: &IDBKeyPath) {
        match path {
            IDBKeyPath::Null => self.U8(0),
            IDBKeyPath::String(units) => {
                self.U8(1);
                self.Units(units);
            }
            IDBKeyPath::Array(paths) => {
                self.U8(2);
                self.U32(paths.len() as u32);
                for path in paths {
                    self.Units(path);
                }
            }
        }
    }
    fn Metadata(&mut self, metadata: &IDBDatabaseMetadata) {
        self.Units(&metadata.name);
        self.I64(metadata.version);
        self.I64(metadata.max_object_store_id);
        self.U32(metadata.object_stores.len() as u32);
        for store in metadata.object_stores.values() {
            self.I64(store.id);
            self.Units(&store.name);
            self.KeyPath(&store.key_path);
            self.Bool(store.auto_increment);
            self.I64(store.max_index_id);
            self.U32(store.indexes.len() as u32);
            for index in store.indexes.values() {
                self.I64(index.id);
                self.Units(&index.name);
                self.KeyPath(&index.key_path);
                self.Bool(index.unique);
                self.Bool(index.multi_entry);
            }
        }
    }
    fn Op(&mut self, op: &JournalOp) {
        match op {
            JournalOp::SetMetadata(metadata) => {
                self.U8(1);
                self.Metadata(metadata);
            }
            JournalOp::CreateObjectStore(store) => {
                self.U8(2);
                self.I64(*store);
            }
            JournalOp::DeleteObjectStore(store) => {
                self.U8(3);
                self.I64(*store);
            }
            JournalOp::CreateIndex { store, index } => {
                self.U8(4);
                self.I64(*store);
                self.I64(*index);
            }
            JournalOp::DeleteIndex { store, index } => {
                self.U8(5);
                self.I64(*store);
                self.I64(*index);
            }
            JournalOp::PutRecord {
                store,
                key,
                value,
                index_keys,
            } => {
                self.U8(6);
                self.I64(*store);
                self.Key(key);
                self.Bytes(value);
                self.U32(index_keys.len() as u32);
                for (index, keys) in index_keys {
                    self.I64(*index);
                    self.Keys(keys);
                }
            }
            JournalOp::DeleteRecord { store, key } => {
                self.U8(7);
                self.I64(*store);
                self.Key(key);
            }
            JournalOp::ClearObjectStore(store) => {
                self.U8(8);
                self.I64(*store);
            }
            JournalOp::SetIndexKeys {
                store,
                primary_key,
                index,
                keys,
            } => {
                self.U8(9);
                self.I64(*store);
                self.Key(primary_key);
                self.I64(*index);
                self.Keys(keys);
            }
            JournalOp::SetKeyGenerator { store, value } => {
                self.U8(10);
                self.I64(*store);
                self.F64(*value);
            }
        }
    }
}

/// A decoding failure: the record is corrupt.
struct Corrupt;

type Decoded<T> = Result<T, Corrupt>;

struct Decoder<'a> {
    bytes: &'a [u8],
}

impl<'a> Decoder<'a> {
    fn Take(&mut self, count: usize) -> Decoded<&'a [u8]> {
        if self.bytes.len() < count {
            return Err(Corrupt);
        }
        let (head, rest) = self.bytes.split_at(count);
        self.bytes = rest;
        Ok(head)
    }
    fn U8(&mut self) -> Decoded<u8> {
        Ok(self.Take(1)?[0])
    }
    fn U32(&mut self) -> Decoded<u32> {
        Ok(u32::from_le_bytes(self.Take(4)?.try_into().unwrap()))
    }
    fn I64(&mut self) -> Decoded<i64> {
        Ok(i64::from_le_bytes(self.Take(8)?.try_into().unwrap()))
    }
    fn F64(&mut self) -> Decoded<f64> {
        Ok(f64::from_bits(u64::from_le_bytes(self.Take(8)?.try_into().unwrap())))
    }
    fn Bool(&mut self) -> Decoded<bool> {
        match self.U8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Corrupt),
        }
    }
    /// A count of items at least `item_bytes` long each.
    fn Count(&mut self, item_bytes: usize) -> Decoded<usize> {
        let count = self.U32()? as usize;
        if count.saturating_mul(item_bytes) > self.bytes.len() {
            return Err(Corrupt);
        }
        Ok(count)
    }
    fn Bytes(&mut self) -> Decoded<&'a [u8]> {
        let count = self.Count(1)?;
        self.Take(count)
    }
    fn Units(&mut self) -> Decoded<Vec<u16>> {
        let count = self.Count(2)?;
        Ok(self
            .Take(count * 2)?
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect())
    }
    fn Key(&mut self) -> Decoded<IDBKey> {
        Ok(match self.U8()? {
            1 => IDBKey::Number(self.F64()?),
            2 => IDBKey::Date(self.F64()?),
            3 => IDBKey::String(self.Units()?),
            4 => IDBKey::Binary(self.Bytes()?.to_vec()),
            5 => {
                let count = self.Count(1)?;
                let mut items = Vec::with_capacity(count);
                for _ in 0..count {
                    items.push(self.Key()?);
                }
                IDBKey::Array(items)
            }
            _ => return Err(Corrupt),
        })
    }
    fn Keys(&mut self) -> Decoded<Vec<IDBKey>> {
        let count = self.Count(1)?;
        let mut keys = Vec::with_capacity(count);
        for _ in 0..count {
            keys.push(self.Key()?);
        }
        Ok(keys)
    }
    fn KeyPath(&mut self) -> Decoded<IDBKeyPath> {
        Ok(match self.U8()? {
            0 => IDBKeyPath::Null,
            1 => IDBKeyPath::String(self.Units()?),
            2 => {
                let count = self.Count(4)?;
                let mut paths = Vec::with_capacity(count);
                for _ in 0..count {
                    paths.push(self.Units()?);
                }
                IDBKeyPath::Array(paths)
            }
            _ => return Err(Corrupt),
        })
    }
    fn Metadata(&mut self) -> Decoded<IDBDatabaseMetadata> {
        let name = self.Units()?;
        let version = self.I64()?;
        let max_object_store_id = self.I64()?;
        let store_count = self.Count(1)?;
        let mut object_stores = BTreeMap::new();
        for _ in 0..store_count {
            let id = self.I64()?;
            let name = self.Units()?;
            let key_path = self.KeyPath()?;
            let auto_increment = self.Bool()?;
            let max_index_id = self.I64()?;
            let index_count = self.Count(1)?;
            let mut indexes = BTreeMap::new();
            for _ in 0..index_count {
                let index = IDBIndexMetadata {
                    id: self.I64()?,
                    name: self.Units()?,
                    key_path: self.KeyPath()?,
                    unique: self.Bool()?,
                    multi_entry: self.Bool()?,
                };
                indexes.insert(index.id, index);
            }
            object_stores.insert(
                id,
                IDBObjectStoreMetadata {
                    id,
                    name,
                    key_path,
                    auto_increment,
                    indexes,
                    max_index_id,
                },
            );
        }
        Ok(IDBDatabaseMetadata {
            name,
            version,
            object_stores,
            max_object_store_id,
        })
    }
    fn Op(&mut self) -> Decoded<JournalOp> {
        Ok(match self.U8()? {
            1 => JournalOp::SetMetadata(self.Metadata()?),
            2 => JournalOp::CreateObjectStore(self.I64()?),
            3 => JournalOp::DeleteObjectStore(self.I64()?),
            4 => JournalOp::CreateIndex {
                store: self.I64()?,
                index: self.I64()?,
            },
            5 => JournalOp::DeleteIndex {
                store: self.I64()?,
                index: self.I64()?,
            },
            6 => {
                let store = self.I64()?;
                let key = self.Key()?;
                let value: Arc<[u8]> = Arc::from(self.Bytes()?);
                let count = self.Count(12)?;
                let mut index_keys = Vec::with_capacity(count);
                for _ in 0..count {
                    let index = self.I64()?;
                    index_keys.push((index, self.Keys()?));
                }
                JournalOp::PutRecord {
                    store,
                    key,
                    value,
                    index_keys,
                }
            }
            7 => JournalOp::DeleteRecord {
                store: self.I64()?,
                key: self.Key()?,
            },
            8 => JournalOp::ClearObjectStore(self.I64()?),
            9 => JournalOp::SetIndexKeys {
                store: self.I64()?,
                primary_key: self.Key()?,
                index: self.I64()?,
                keys: self.Keys()?,
            },
            10 => JournalOp::SetKeyGenerator {
                store: self.I64()?,
                value: self.F64()?,
            },
            _ => return Err(Corrupt),
        })
    }
}

fn EncodeHeader(storage_key: &str, name: &[u16]) -> Vec<u8> {
    let mut encoder = Encoder { bytes: Vec::new() };
    encoder.U8(RECORD_HEADER);
    encoder.Bytes(storage_key.as_bytes());
    encoder.Units(name);
    encoder.bytes
}

fn EncodeBatch(ops: &[JournalOp]) -> Vec<u8> {
    let mut encoder = Encoder { bytes: Vec::new() };
    encoder.U8(RECORD_BATCH);
    encoder.U32(ops.len() as u32);
    for op in ops {
        encoder.Op(op);
    }
    encoder.bytes
}

/// A payload framed as one record.
fn Frame(payload: &[u8]) -> Vec<u8> {
    let mut record = Vec::with_capacity(payload.len() + 8);
    record.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    record.extend_from_slice(&crc32fast::hash(payload).to_le_bytes());
    record.extend_from_slice(payload);
    record
}

// ---- File names (content/browser/indexed_db/file_path_util.cc) ----

/// storage::GetIdentifierFromOrigin (storage/common/database/
/// database_identifier.cc) for a serialized origin
/// (`scheme://host[:port]`): `scheme_host_port`, port 0 when the origin
/// has none. Characters a file name cannot hold become '_' (an IPv6
/// host's brackets and colons).
pub(crate) fn OriginIdentifier(storage_key: &str) -> String {
    let (scheme, rest) = storage_key.split_once("://").unwrap_or((storage_key, ""));
    let (host, port) = match rest.rsplit_once(':') {
        Some((host, port))
            if !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            (host, port)
        }
        _ => (rest, "0"),
    };
    let sanitize = |text: &str| -> String {
        text.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    };
    format!("{}_{}_{}", sanitize(scheme), sanitize(host), port)
}

/// RFC 4648 Base32 without padding (base::Base32Encode, OMIT_PADDING).
fn Base32Encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = String::with_capacity(bytes.len().div_ceil(5) * 8);
    let mut buffer: u32 = 0;
    let mut bits = 0;
    for byte in bytes {
        buffer = ((buffer << 8) | u32::from(*byte)) & 0xFFFF;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[((buffer >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// file_path_util.cc DatabaseNameToFileName: "0" for the empty name, else
/// the Base32 of the SHA-256 of the name's UTF-16 code units
/// (`base::as_byte_span(db_name)`, little-endian on every supported
/// platform).
pub(crate) fn DatabaseFileName(name: &[u16]) -> String {
    use sha2::Digest;
    if name.is_empty() {
        return "0".to_owned();
    }
    let mut hasher = sha2::Sha256::new();
    for unit in name {
        hasher.update(unit.to_le_bytes());
    }
    Base32Encode(&hasher.finalize())
}

/// Whether `file_name` can be a database file
/// (file_path_util.cc EnumerateDatabasesInDirectory: "0", or the Base32 of
/// a SHA-256 digest).
fn IsDatabaseFileName(file_name: &str) -> bool {
    file_name == "0"
        || (file_name.len() == 52
            && file_name
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || (b'2'..=b'7').contains(&byte)))
}

// ---- The store ----

/// One database file open for appending.
struct DatabaseFile {
    path: PathBuf,
    file: File,
    /// Its length: where the next record goes.
    length: u64,
    /// Its length right after its last snapshot (or creation).
    snapshot_length: u64,
}

/// A database read back from disk: its name and the write batches to
/// replay, in commit order.
pub(crate) struct LoadedDatabase {
    pub name: Vec<u16>,
    pub batches: Vec<Vec<JournalOp>>,
    /// Whether its log has outgrown its live data.
    pub needs_compaction: bool,
}

/// IndexedDBBackingStore for every storage key under one IndexedDB
/// directory.
pub(crate) struct BackingStore {
    /// `<profile>/IndexedDB`.
    root: PathBuf,
    files: HashMap<(StorageKey, Vec<u16>), DatabaseFile>,
}

impl BackingStore {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self {
            root,
            files: HashMap::new(),
        }
    }

    fn OriginDirectory(&self, storage_key: &str) -> PathBuf {
        self.root.join(OriginIdentifier(storage_key))
    }

    /// BucketContext::InitBackingStore for `storage_key`: read every
    /// database file of its directory. Unreadable or foreign files are
    /// skipped; a torn tail is cut off.
    pub(crate) fn LoadStorageKey(&mut self, storage_key: &str) -> Vec<LoadedDatabase> {
        let directory = self.OriginDirectory(storage_key);
        let Ok(entries) = fs::read_dir(&directory) else {
            return Vec::new();
        };
        let mut loaded = Vec::new();
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let Some(file_name) = file_name.to_str() else {
                continue;
            };
            if !IsDatabaseFileName(file_name) {
                // A compaction that never reached its rename.
                if file_name.ends_with(".compact") {
                    let _ = fs::remove_file(entry.path());
                }
                continue;
            }
            match self.LoadDatabaseFile(storage_key, &entry.path()) {
                Ok(Some(database)) => loaded.push(database),
                Ok(None) => {}
                Err(error) => eprintln!(
                    "rechrom-indexeddb-error\tload\t{}\t{error}",
                    entry.path().display()
                ),
            }
        }
        loaded
    }

    fn LoadDatabaseFile(&mut self, storage_key: &str, path: &Path) -> io::Result<Option<LoadedDatabase>> {
        let mut file = OpenOptions::new().read(true).write(true).open(path)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        if bytes.len() < MAGIC.len() || &bytes[..MAGIC.len()] != MAGIC {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "not an IndexedDB database file"));
        }
        let mut offset = MAGIC.len();
        let mut header: Option<(String, Vec<u16>)> = None;
        let mut batches = Vec::new();
        let mut snapshot_length = 0u64;
        // leveldb::log::Reader: read whole, checksummed records; stop at
        // the first torn or corrupt one.
        while bytes.len() - offset >= 8 {
            let length = u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
            let checksum = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap());
            if length > MAX_RECORD_BYTES || bytes.len() - offset - 8 < length as usize {
                break;
            }
            let payload = &bytes[offset + 8..offset + 8 + length as usize];
            if crc32fast::hash(payload) != checksum {
                break;
            }
            let mut decoder = Decoder { bytes: payload };
            let Ok(kind) = decoder.U8() else {
                break;
            };
            let parsed = match (kind, header.is_some()) {
                (RECORD_HEADER, false) => (|| -> Decoded<()> {
                    let key = String::from_utf8(decoder.Bytes()?.to_vec()).map_err(|_| Corrupt)?;
                    let name = decoder.Units()?;
                    header = Some((key, name));
                    Ok(())
                })(),
                (RECORD_BATCH, true) => (|| -> Decoded<()> {
                    let count = decoder.Count(1)?;
                    let mut ops = Vec::with_capacity(count);
                    for _ in 0..count {
                        ops.push(decoder.Op()?);
                    }
                    batches.push(ops);
                    Ok(())
                })(),
                _ => Err(Corrupt),
            };
            if parsed.is_err() {
                break;
            }
            offset += 8 + length as usize;
            // The first batch after the header is the creation or the
            // snapshot a compaction wrote.
            if batches.len() <= 1 {
                snapshot_length = offset as u64;
            }
        }
        let Some((key, name)) = header else {
            // Torn before its header committed: nothing was stored.
            drop(file);
            fs::remove_file(path)?;
            return Ok(None);
        };
        if key != storage_key {
            // Another origin whose identifier collides; not ours.
            return Ok(None);
        }
        if offset < bytes.len() {
            eprintln!(
                "rechrom-indexeddb-error\ttruncate\t{}\t{} bytes",
                path.display(),
                bytes.len() - offset
            );
            file.set_len(offset as u64)?;
        }
        let length = offset as u64;
        let needs_compaction = length >= COMPACTION_MIN_BYTES && length >= snapshot_length * 2;
        self.files.insert(
            (storage_key.to_owned(), name.clone()),
            DatabaseFile {
                path: path.to_owned(),
                file,
                length,
                snapshot_length,
            },
        );
        Ok(Some(LoadedDatabase {
            name,
            batches,
            needs_compaction,
        }))
    }

    /// Create database file `path` holding the header and `batch`, written
    /// whole and synced before it is visible under its name.
    fn WriteNewFile(path: &Path, storage_key: &str, name: &[u16], batch: &[JournalOp]) -> io::Result<u64> {
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&Frame(&EncodeHeader(storage_key, name)));
        bytes.extend_from_slice(&Frame(&EncodeBatch(batch)));
        let mut file = File::create(path)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        Ok(bytes.len() as u64)
    }

    /// Commit `batch` to database `name` of `storage_key`: one record
    /// appended (TransactionImpl::CommitPhaseOne's write batch). With
    /// `sync` the write reaches the disk before this returns (Strict
    /// durability; leveldb WriteOptions::sync); otherwise it is handed to
    /// the operating system.
    pub(crate) fn Commit(&mut self, storage_key: &str, name: &[u16], batch: &[JournalOp], sync: bool) -> io::Result<()> {
        if batch.is_empty() {
            return Ok(());
        }
        let file_key = (storage_key.to_owned(), name.to_vec());
        if !self.files.contains_key(&file_key) {
            // The database's first commit creates its file, atomically:
            // written aside, then renamed into place.
            let directory = self.OriginDirectory(storage_key);
            fs::create_dir_all(&directory)?;
            let path = directory.join(DatabaseFileName(name));
            let staging = directory.join(format!("{}.compact", DatabaseFileName(name)));
            let length = Self::WriteNewFile(&staging, storage_key, name, batch)?;
            fs::rename(&staging, &path)?;
            let file = OpenOptions::new().read(true).write(true).open(&path)?;
            self.files.insert(
                file_key,
                DatabaseFile {
                    path,
                    file,
                    length,
                    snapshot_length: length,
                },
            );
            return Ok(());
        }
        let database = self.files.get_mut(&file_key).unwrap();
        let record = Frame(&EncodeBatch(batch));
        let written = (|| -> io::Result<()> {
            database.file.seek(SeekFrom::Start(database.length))?;
            database.file.write_all(&record)?;
            if sync {
                database.file.sync_data()?;
            }
            Ok(())
        })();
        match written {
            Ok(()) => {
                database.length += record.len() as u64;
                Ok(())
            }
            Err(error) => {
                // Cut a partial record off so the next commit follows the
                // last whole one.
                let _ = database.file.set_len(database.length);
                Err(error)
            }
        }
    }

    /// Whether database `name`'s log has outgrown its last snapshot.
    pub(crate) fn NeedsCompaction(&self, storage_key: &str, name: &[u16]) -> bool {
        self.files
            .get(&(storage_key.to_owned(), name.to_vec()))
            .is_some_and(|database| {
                database.length >= COMPACTION_MIN_BYTES
                    && database.length >= database.snapshot_length * 2
            })
    }

    /// Replace database `name`'s log with `snapshot` (its live state as
    /// one batch): written aside, synced, then renamed over the log.
    pub(crate) fn Compact(&mut self, storage_key: &str, name: &[u16], snapshot: &[JournalOp]) -> io::Result<()> {
        let file_key = (storage_key.to_owned(), name.to_vec());
        let Some(database) = self.files.remove(&file_key) else {
            return Ok(());
        };
        let staging = database.path.with_file_name(format!("{}.compact", DatabaseFileName(name)));
        let path = database.path.clone();
        let result = (|| -> io::Result<u64> {
            let length = Self::WriteNewFile(&staging, storage_key, name, snapshot)?;
            // Windows renames over a file only once no handle holds it.
            drop(database.file);
            fs::rename(&staging, &path)?;
            Ok(length)
        })();
        let length = match result {
            Ok(length) => length,
            Err(error) => {
                let _ = fs::remove_file(&staging);
                let file = OpenOptions::new().read(true).write(true).open(&path)?;
                self.files.insert(
                    file_key,
                    DatabaseFile {
                        path,
                        file,
                        length: database.length,
                        snapshot_length: database.snapshot_length,
                    },
                );
                return Err(error);
            }
        };
        let file = OpenOptions::new().read(true).write(true).open(&path)?;
        self.files.insert(
            file_key,
            DatabaseFile {
                path,
                file,
                length,
                snapshot_length: length,
            },
        );
        Ok(())
    }

    /// DeleteRequest::DoDelete's backing store half
    /// (BackingStore::DeleteDatabase): the database's file goes.
    pub(crate) fn DeleteDatabase(&mut self, storage_key: &str, name: &[u16]) -> io::Result<()> {
        let path = match self.files.remove(&(storage_key.to_owned(), name.to_vec())) {
            Some(database) => database.path,
            None => self.OriginDirectory(storage_key).join(DatabaseFileName(name)),
        };
        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => {
                // The origin's directory goes with its last database.
                let _ = fs::remove_dir(self.OriginDirectory(storage_key));
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_chromium_file_path_util() {
        assert_eq!(OriginIdentifier("https://example.com"), "https_example.com_0");
        assert_eq!(OriginIdentifier("http://localhost:8080"), "http_localhost_8080");
        assert_eq!(DatabaseFileName(&[]), "0");
        let name: Vec<u16> = "db".encode_utf16().collect();
        let file = DatabaseFileName(&name);
        assert_eq!(file.len(), 52);
        assert!(IsDatabaseFileName(&file));
    }

    #[test]
    fn ops_round_trip() {
        let mut metadata = IDBDatabaseMetadata::new("db".encode_utf16().collect());
        metadata.version = 3;
        metadata.object_stores.insert(
            1,
            IDBObjectStoreMetadata::new(1, vec![115], IDBKeyPath::String(vec![105, 100]), true),
        );
        let ops = vec![
            JournalOp::SetMetadata(metadata),
            JournalOp::PutRecord {
                store: 1,
                key: IDBKey::Array(vec![IDBKey::Number(1.5), IDBKey::String(vec![97])]),
                value: Arc::from(&b"value"[..]),
                index_keys: vec![(2, vec![IDBKey::Date(4.0), IDBKey::Binary(vec![1, 2])])],
            },
            JournalOp::SetKeyGenerator { store: 1, value: 7.0 },
            JournalOp::DeleteRecord {
                store: 1,
                key: IDBKey::Number(2.0),
            },
        ];
        let payload = EncodeBatch(&ops);
        let mut decoder = Decoder { bytes: &payload };
        assert_eq!(decoder.U8().ok(), Some(RECORD_BATCH));
        let count = decoder.Count(1).ok().unwrap();
        let decoded: Vec<JournalOp> = (0..count).map(|_| decoder.Op().ok().unwrap()).collect();
        assert_eq!(decoded, ops);
    }
}
