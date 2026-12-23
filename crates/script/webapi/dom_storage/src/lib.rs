//! The browser side of Web Storage: the storage areas behind
//! Window.localStorage and Window.sessionStorage, which outlive every
//! Window that reads them (Chromium components/services/storage/
//! dom_storage at 6c1d401f).
//!
//! Chromium splits an area across processes: the renderer's
//! CachedStorageArea (third_party/blink/renderer/modules/storage/
//! cached_storage_area.cc) caches the browser's StorageAreaImpl
//! (components/services/storage/dom_storage/storage_area_impl.cc) and
//! mirrors its quota check. Rechrom's Pages share one process, so the one
//! [`StorageAreaImpl`] of a storage key is both: every Window of that
//! storage key holds the same area (Blink's StorageArea, the per-Window
//! script object, lives in `webapi_window::storage`).
//!
//! Owners:
//! - [`LocalStorageImpl`] (local_storage_impl.cc): one per profile, shared
//!   by every Page and frame of the process (Blink's StorageController::
//!   GetInstance, storage_controller.cc:44-51, whose local-storage
//!   namespace has one CachedStorageArea per StorageKey,
//!   storage_namespace.cc:73-121; LocalStorageImpl::GetOrCreateStorageArea,
//!   local_storage_impl.cc:577-591). On disk its areas are a `record_log`
//!   in the profile's `Local Storage` directory (Chromium keeps a LevelDB
//!   there); in memory for an ephemeral profile.
//! - [`SessionStorageNamespace`] (Blink StorageNamespace, the Page
//!   supplement StorageNamespace::From(page) that DOMWindowStorage::
//!   GetOrCreateSessionStorage reads, dom_window_storage.cc:134-148; the
//!   browser's SessionStorageNamespaceImpl of the tab's WebContents): one
//!   per Page, kept across the Page's navigations, never on disk.
//!
//! Storage keys are the Window's serialized origin (the BlinkStorageKey of
//! a first-party context, LocalDOMWindow::GetStorageKey).
//!
//! The localStorage file. Its magic is [`MAGIC`]; its first record is a
//! snapshot of every area, each later record one committed change (Put,
//! Delete or DeleteAll of one storage key). Chromium batches an area's
//! changes for kCommitDefaultDelaySecs (local_storage_impl.cc:45-69)
//! before writing them to LevelDB; Rechrom hands each change to the
//! operating system as it happens (no sync), so a change survives the
//! process ending without a shutdown step. Once the file has outgrown the
//! live areas it is compacted into one snapshot.

// Chromium identifiers keep their source spelling.
#![allow(non_snake_case)]
#![allow(non_upper_case_globals)]

use record_log::AppendLog;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

/// mojom::blink::StorageArea::kPerStorageAreaQuota (storage_area.mojom):
/// 10 MiB of UTF-16 keys and values per storage area.
pub const kPerStorageAreaQuota: usize = 10 * 1024 * 1024;

/// The first bytes of the localStorage file.
pub const MAGIC: &[u8; 8] = b"RCLSTG\x00\x01";

/// The localStorage file's name in the `Local Storage` directory.
pub const LOCAL_STORAGE_FILE_NAME: &str = "localstorage.log";

/// The file is compacted once it is larger than this and at least twice its
/// last snapshot.
const COMPACTION_MIN_BYTES: u64 = 1 << 20;

/// A poisoned lock still holds a consistent map: every mutation below
/// completes before anything that can panic.
fn Lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// One storage area's map (Blink StorageAreaMap, storage_area_map.cc): the
/// key / value pairs in insertion order and the quota used, in UTF-16 bytes
/// of keys and values (StorageAreaMap::QuotaUsed).
#[derive(Default)]
struct StorageAreaMap {
    entries: Vec<(Vec<u16>, Vec<u16>)>,
    quota_used: usize,
}

impl StorageAreaMap {
    fn Find(&self, key: &[u16]) -> Option<usize> {
        self.entries.iter().position(|(k, _)| k == key)
    }

    /// StorageAreaMap::SetItemInternal / StorageAreaImpl::Put
    /// (storage_area_impl.cc:331-347): only a size increase past the quota
    /// fails. `check_quota` is off for the replay of what was stored.
    fn SetItem(&mut self, key: Vec<u16>, value: Vec<u16>, check_quota: bool) -> bool {
        let new_size = (key.len() + value.len()) * 2;
        let old = self.Find(&key);
        let old_size = old.map_or(0, |index| {
            let (k, v) = &self.entries[index];
            (k.len() + v.len()) * 2
        });
        let quota_used = self.quota_used - old_size + new_size;
        if check_quota && new_size > old_size && quota_used > kPerStorageAreaQuota {
            return false;
        }
        self.quota_used = quota_used;
        match old {
            Some(index) => self.entries[index].1 = value,
            None => self.entries.push((key, value)),
        }
        true
    }

    /// StorageAreaImpl::Delete: whether the key was there.
    fn RemoveItem(&mut self, key: &[u16]) -> bool {
        let Some(index) = self.Find(key) else {
            return false;
        };
        let (k, v) = self.entries.remove(index);
        self.quota_used -= (k.len() + v.len()) * 2;
        true
    }

    /// StorageAreaImpl::DeleteAll: whether the map had entries.
    fn Clear(&mut self) -> bool {
        let had_entries = !self.entries.is_empty();
        *self = StorageAreaMap::default();
        had_entries
    }
}

/// One storage area (StorageAreaImpl with the renderer's CachedStorageArea
/// folded in): the map of one storage key in one namespace. A localStorage
/// area commits each change to its LocalStorageImpl's file.
pub struct StorageAreaImpl {
    map: Mutex<StorageAreaMap>,
    /// The LocalStorageImpl this area commits to and its storage key
    /// (LocalStorageImpl::StorageAreaHolder, local_storage_impl.cc:72-170);
    /// None for a session area or an unshared one.
    database: Option<(Weak<LocalStorageImpl>, String)>,
}

impl StorageAreaImpl {
    /// An area no namespace holds: a Window's own, for an origin without a
    /// shared storage key (an opaque origin) or a Window outside a Page.
    pub fn new() -> Arc<Self> {
        Self::WithMap(StorageAreaMap::default(), None)
    }

    fn WithMap(map: StorageAreaMap, database: Option<(Weak<LocalStorageImpl>, String)>) -> Arc<Self> {
        Arc::new(Self {
            map: Mutex::new(map),
            database,
        })
    }

    /// CachedStorageArea::GetLength.
    pub fn GetLength(&self) -> u32 {
        Lock(&self.map).entries.len() as u32
    }

    /// CachedStorageArea::GetKey: the key at `index`, None past the end.
    pub fn GetKey(&self, index: u32) -> Option<Vec<u16>> {
        Lock(&self.map)
            .entries
            .get(index as usize)
            .map(|(key, _)| key.clone())
    }

    /// CachedStorageArea::GetItem: None without the key.
    pub fn GetItem(&self, key: &[u16]) -> Option<Vec<u16>> {
        let map = Lock(&self.map);
        map.Find(key).map(|index| map.entries[index].1.clone())
    }

    /// The keys in order (StorageArea::NamedPropertyEnumerator,
    /// storage_area.cc:150-167).
    pub fn Keys(&self) -> Vec<Vec<u16>> {
        Lock(&self.map)
            .entries
            .iter()
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// The LocalStorageImpl this area commits to, with its storage key.
    fn Database(&self) -> Option<(Arc<LocalStorageImpl>, &str)> {
        let (database, storage_key) = self.database.as_ref()?;
        Some((database.upgrade()?, storage_key.as_str()))
    }

    /// CachedStorageArea::SetItem -> StorageAreaImpl::Put: false when the
    /// new value would exceed the area's quota (storage_area_impl.cc:
    /// 331-347); a stored change is committed (:349-358).
    pub fn SetItem(&self, key: Vec<u16>, value: Vec<u16>) -> bool {
        let Some((database, storage_key)) = self.Database() else {
            return Lock(&self.map).SetItem(key, value, true);
        };
        // Lock order: the file, then the map, so the file's records follow
        // the maps' order.
        let mut log = Lock(&database.log);
        let record = EncodeChange(storage_key, &Change::Put(&key, &value));
        if !Lock(&self.map).SetItem(key, value, true) {
            return false;
        }
        database.Commit(&mut log, &record);
        true
    }

    /// CachedStorageArea::RemoveItem -> StorageAreaImpl::Delete
    /// (storage_area_impl.cc:372-452).
    pub fn RemoveItem(&self, key: &[u16]) {
        let Some((database, storage_key)) = self.Database() else {
            Lock(&self.map).RemoveItem(key);
            return;
        };
        let mut log = Lock(&database.log);
        if Lock(&self.map).RemoveItem(key) {
            database.Commit(&mut log, &EncodeChange(storage_key, &Change::Delete(key)));
        }
    }

    /// CachedStorageArea::Clear -> StorageAreaImpl::DeleteAll
    /// (storage_area_impl.cc:454-502).
    pub fn Clear(&self) {
        let Some((database, storage_key)) = self.Database() else {
            Lock(&self.map).Clear();
            return;
        };
        let mut log = Lock(&database.log);
        if Lock(&self.map).Clear() {
            database.Commit(&mut log, &EncodeChange(storage_key, &Change::DeleteAll));
        }
    }
}

/// The session storage of one Page (Blink StorageNamespace for session
/// storage, storage_namespace.cc:51-71; the browser's
/// SessionStorageNamespaceImpl): one area per storage key
/// (StorageNamespace::GetCachedArea, storage_namespace.cc:73-121), shared by
/// every frame of the Page with that key and kept across the Page's
/// navigations. A new Page starts with a new namespace.
#[derive(Default)]
pub struct SessionStorageNamespace {
    areas: Mutex<HashMap<String, Arc<StorageAreaImpl>>>,
}

impl SessionStorageNamespace {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// StorageNamespace::GetCachedArea: the namespace's area of
    /// `storage_key`, created empty on first use.
    pub fn GetCachedArea(&self, storage_key: &str) -> Arc<StorageAreaImpl> {
        Lock(&self.areas)
            .entry(storage_key.to_owned())
            .or_insert_with(StorageAreaImpl::new)
            .clone()
    }
}

/// The profile's local storage (LocalStorageImpl, local_storage_impl.cc):
/// one area per storage key for every Page of the process, in memory or
/// over the profile's `Local Storage` file.
pub struct LocalStorageImpl {
    self_: Weak<Self>,
    /// LocalStorageImpl::areas_: every area of the profile. An on-disk
    /// profile opens all of them when the file is read.
    areas: Mutex<HashMap<String, Arc<StorageAreaImpl>>>,
    /// The open file; None in memory (and after the file failed).
    log: Mutex<Option<AppendLog>>,
}

impl LocalStorageImpl {
    /// Local storage kept in memory (an off-the-record or ephemeral
    /// profile, tests).
    pub fn new() -> Arc<Self> {
        Self::WithAreas(HashMap::new(), None)
    }

    /// Local storage over `directory` (`<profile>/Local Storage`,
    /// LocalStorageImpl's partition directory): the file there is read,
    /// replaying every committed change, or created empty.
    pub fn OnDisk(directory: &Path) -> io::Result<Arc<Self>> {
        fs::create_dir_all(directory)?;
        let path: PathBuf = directory.join(LOCAL_STORAGE_FILE_NAME);
        let mut maps: HashMap<String, StorageAreaMap> = HashMap::new();
        let log = if path.exists() {
            let (log, cut) = AppendLog::Open(&path, MAGIC, 1, |payload| {
                Replay(payload, &mut maps).is_ok()
            })?;
            if cut > 0 {
                eprintln!(
                    "rechrom-local-storage-error\ttruncated\t{}\t{cut} bytes",
                    path.display()
                );
            }
            log
        } else {
            AppendLog::Create(&path, MAGIC, &[EncodeSnapshot(&HashMap::new()).as_slice()])?
        };
        Ok(Self::WithAreas(maps, Some(log)))
    }

    fn WithAreas(maps: HashMap<String, StorageAreaMap>, log: Option<AppendLog>) -> Arc<Self> {
        Arc::new_cyclic(|self_: &Weak<Self>| Self {
            self_: self_.clone(),
            areas: Mutex::new(
                maps.into_iter()
                    .map(|(storage_key, map)| {
                        let database = log.is_some().then(|| (self_.clone(), storage_key.clone()));
                        (storage_key, StorageAreaImpl::WithMap(map, database))
                    })
                    .collect(),
            ),
            log: Mutex::new(log),
        })
    }

    /// LocalStorageImpl::GetOrCreateStorageArea (local_storage_impl.cc:
    /// 577-591): the profile's area of `storage_key`.
    pub fn GetOrCreateStorageArea(&self, storage_key: &str) -> Arc<StorageAreaImpl> {
        let persistent = Lock(&self.log).is_some();
        Lock(&self.areas)
            .entry(storage_key.to_owned())
            .or_insert_with(|| {
                let database = persistent.then(|| (self.self_.clone(), storage_key.to_owned()));
                StorageAreaImpl::WithMap(StorageAreaMap::default(), database)
            })
            .clone()
    }

    /// Append one change record (StorageAreaImpl::CommitChanges, storage_
    /// area_impl.cc:717-782), then compact the file once it has outgrown
    /// the live areas. Called with the file locked and no map locked.
    fn Commit(&self, log: &mut Option<AppendLog>, record: &[u8]) {
        let Some(file) = log.as_mut() else {
            return;
        };
        if let Err(error) = file.Append(record, false) {
            // LocalStorageImpl::OnCommitResult (local_storage_impl.cc:
            // 662-703): the areas stay in memory once the database fails.
            eprintln!(
                "rechrom-local-storage-error\tcommit\t{}\t{error}",
                file.Path().display()
            );
            *log = None;
            return;
        }
        if !file.NeedsCompaction(COMPACTION_MIN_BYTES) {
            return;
        }
        let snapshot = {
            let areas = Lock(&self.areas);
            let mut maps = Vec::with_capacity(areas.len());
            for (storage_key, area) in areas.iter() {
                let map = Lock(&area.map);
                maps.push((storage_key.clone(), map.entries.clone()));
            }
            EncodeSnapshotEntries(&maps)
        };
        if let Err(error) = file.Compact(MAGIC, &[snapshot.as_slice()]) {
            eprintln!(
                "rechrom-local-storage-error\tcompact\t{}\t{error}",
                file.Path().display()
            );
        }
    }
}

// ---- The file's records ----

const RECORD_SNAPSHOT: u8 = 0;
const RECORD_PUT: u8 = 1;
const RECORD_DELETE: u8 = 2;
const RECORD_DELETE_ALL: u8 = 3;

/// One committed change of one area.
enum Change<'a> {
    Put(&'a [u16], &'a [u16]),
    Delete(&'a [u16]),
    DeleteAll,
}

fn PutU32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn PutStr(bytes: &mut Vec<u8>, value: &str) {
    PutU32(bytes, value.len() as u32);
    bytes.extend_from_slice(value.as_bytes());
}

fn PutUnits(bytes: &mut Vec<u8>, units: &[u16]) {
    PutU32(bytes, units.len() as u32);
    for unit in units {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
}

fn EncodeChange(storage_key: &str, change: &Change<'_>) -> Vec<u8> {
    let mut bytes = Vec::new();
    match change {
        Change::Put(key, value) => {
            bytes.push(RECORD_PUT);
            PutStr(&mut bytes, storage_key);
            PutUnits(&mut bytes, key);
            PutUnits(&mut bytes, value);
        }
        Change::Delete(key) => {
            bytes.push(RECORD_DELETE);
            PutStr(&mut bytes, storage_key);
            PutUnits(&mut bytes, key);
        }
        Change::DeleteAll => {
            bytes.push(RECORD_DELETE_ALL);
            PutStr(&mut bytes, storage_key);
        }
    }
    bytes
}

/// A snapshot record: every area's storage key and entries, in order.
fn EncodeSnapshotEntries(areas: &[(String, Vec<(Vec<u16>, Vec<u16>)>)]) -> Vec<u8> {
    let mut bytes = vec![RECORD_SNAPSHOT];
    PutU32(&mut bytes, areas.len() as u32);
    for (storage_key, entries) in areas {
        PutStr(&mut bytes, storage_key);
        PutU32(&mut bytes, entries.len() as u32);
        for (key, value) in entries {
            PutUnits(&mut bytes, key);
            PutUnits(&mut bytes, value);
        }
    }
    bytes
}

fn EncodeSnapshot(maps: &HashMap<String, StorageAreaMap>) -> Vec<u8> {
    let areas: Vec<_> = maps
        .iter()
        .map(|(storage_key, map)| (storage_key.clone(), map.entries.clone()))
        .collect();
    EncodeSnapshotEntries(&areas)
}

/// A decoding failure: the record is corrupt.
struct Corrupt;

struct Decoder<'a> {
    bytes: &'a [u8],
}

impl<'a> Decoder<'a> {
    fn Take(&mut self, count: usize) -> Result<&'a [u8], Corrupt> {
        if self.bytes.len() < count {
            return Err(Corrupt);
        }
        let (head, rest) = self.bytes.split_at(count);
        self.bytes = rest;
        Ok(head)
    }
    fn U8(&mut self) -> Result<u8, Corrupt> {
        Ok(self.Take(1)?[0])
    }
    fn U32(&mut self) -> Result<u32, Corrupt> {
        Ok(u32::from_le_bytes(self.Take(4)?.try_into().unwrap()))
    }
    fn Str(&mut self) -> Result<String, Corrupt> {
        let length = self.U32()? as usize;
        String::from_utf8(self.Take(length)?.to_vec()).map_err(|_| Corrupt)
    }
    fn Units(&mut self) -> Result<Vec<u16>, Corrupt> {
        let length = self.U32()? as usize;
        let bytes = self.Take(length.checked_mul(2).ok_or(Corrupt)?)?;
        Ok(bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect())
    }
}

/// Apply one record of the file to `maps`. A corrupt record ends the
/// replay (record_log cuts it and everything after it away).
fn Replay(payload: &[u8], maps: &mut HashMap<String, StorageAreaMap>) -> Result<(), Corrupt> {
    let mut decoder = Decoder { bytes: payload };
    match decoder.U8()? {
        RECORD_SNAPSHOT => {
            // Decode the whole snapshot before applying it.
            let mut snapshot = HashMap::new();
            for _ in 0..decoder.U32()? {
                let storage_key = decoder.Str()?;
                let mut map = StorageAreaMap::default();
                for _ in 0..decoder.U32()? {
                    let key = decoder.Units()?;
                    let value = decoder.Units()?;
                    map.SetItem(key, value, false);
                }
                snapshot.insert(storage_key, map);
            }
            *maps = snapshot;
        }
        RECORD_PUT => {
            let storage_key = decoder.Str()?;
            let key = decoder.Units()?;
            let value = decoder.Units()?;
            maps.entry(storage_key).or_default().SetItem(key, value, false);
        }
        RECORD_DELETE => {
            let storage_key = decoder.Str()?;
            let key = decoder.Units()?;
            if let Some(map) = maps.get_mut(&storage_key) {
                map.RemoveItem(&key);
            }
        }
        RECORD_DELETE_ALL => {
            let storage_key = decoder.Str()?;
            maps.remove(&storage_key);
        }
        _ => return Err(Corrupt),
    }
    if decoder.bytes.is_empty() {
        Ok(())
    } else {
        Err(Corrupt)
    }
}
