//! The persistent cookie store: net::CookieMonster::PersistentCookieStore
//! (net/cookies/cookie_monster.h:793-845) with the one implementation
//! Chromium's network service creates for a profile,
//! net::SQLitePersistentCookieStore (net/extras/sqlite/
//! sqlite_persistent_cookie_store.cc), folded into one concrete type: the
//! interface has no other implementation in Rechrom.
//!
//! Location. NetworkContext::MakeSessionCleanupCookieStore
//! (services/network/network_context.cc:3397-3447) opens the store at the
//! context's `cookie_database_name`, which Chrome sets to
//! `<profile>/Network/Cookies` (chrome::kNetworkDataDirname,
//! chrome::kCookieFilename). An off-the-record context has no file path
//! and no store (network_context.cc:3401-3407): its CookieMonster keeps
//! cookies in memory only.
//!
//! Storage. Rechrom adds no SQLite. The file is a `record_log`: the magic
//! [`MAGIC`], then one record per committed batch (Backend::DoCommit's
//! transaction, sqlite_persistent_cookie_store.cc:1284-1449), each a list
//! of the batched add, access-time and delete operations. Once the log has
//! outgrown the live cookies it is compacted into one snapshot batch of
//! adds. Loading replays every batch into the store's rows; session
//! cookies (DeleteSessionCookiesOnStartup, :1467-1471, as
//! `restore_old_session_cookies` is off) and cookies that expired while
//! the browser was closed are dropped and the log is compacted without
//! them.
//!
//! Batching (Backend::BatchOperation, :1221-1282): operations are queued
//! per cookie row, coalesced (a delete drops what was queued before it; a
//! second access-time update replaces the first), and committed by the
//! store's background sequence kCommitInterval (30 s) after the first
//! queued operation, or at once when kCommitAfterBatchSize (512) operations
//! were queued. Flush commits on the caller (Backend::Flush ->
//! FlushAndNotifyInBackground), and dropping the store commits what is
//! left before its background sequence ends (Backend::Close ->
//! DoCloseInBackground, sqlite_persistent_store_backend_base.cc:234-242).

use super::canonical_cookie::{
    CanonicalCookie, CookieSameSite, CookieSourceScheme, CookieSourceType,
};
use super::cookie_util;
use record_log::AppendLog;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The first bytes of the cookie file.
const MAGIC: &[u8; 8] = b"RCCOOK\x00\x01";

/// sqlite_persistent_cookie_store.cc:1225 kCommitInterval.
const kCommitInterval: Duration = Duration::from_secs(30);
/// sqlite_persistent_cookie_store.cc:1227 kCommitAfterBatchSize.
const kCommitAfterBatchSize: usize = 512;

/// The log is compacted once it is larger than this and at least twice
/// its last snapshot.
const COMPACTION_MIN_BYTES: u64 = 256 << 10;

/// A cookie's row: CanonicalCookie::StrictlyUniqueKey.
type CookieKey = (String, String, String);

/// sqlite_persistent_cookie_store.cc PendingOperation (:430-456): one
/// queued change, holding the cookie's copy ("We do a full copy of the
/// cookie here, and hopefully just here").
#[derive(Clone, Debug)]
enum PendingOperation {
    Add(CanonicalCookie),
    UpdateLastAccessTime(CanonicalCookie),
    Delete(CanonicalCookie),
}

impl PendingOperation {
    fn IsUpdateLastAccessTime(&self) -> bool {
        matches!(self, PendingOperation::UpdateLastAccessTime(_))
    }
}

// ---- Coding (the cookies table's columns, in a simpler format) ----

const OP_ADD: u8 = 1;
const OP_UPDATE_ACCESS_TIME: u8 = 2;
const OP_DELETE: u8 = 3;

struct Encoder {
    bytes: Vec<u8>,
}

impl Encoder {
    fn U8(&mut self, value: u8) {
        self.bytes.push(value);
    }
    fn U16(&mut self, value: u16) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }
    fn U32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }
    fn I64(&mut self, value: i64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }
    fn Bool(&mut self, value: bool) {
        self.U8(value as u8);
    }
    fn Str(&mut self, value: &str) {
        self.U32(value.len() as u32);
        self.bytes.extend_from_slice(value.as_bytes());
    }
    fn Key(&mut self, cookie: &CanonicalCookie) {
        self.Str(cookie.Name());
        self.Str(cookie.Domain());
        self.Str(cookie.Path());
    }
    /// One row of the cookies table (CreateV24Schema's columns that
    /// Rechrom's CanonicalCookie carries).
    fn Cookie(&mut self, cookie: &CanonicalCookie) {
        self.Key(cookie);
        self.Str(cookie.Value());
        self.I64(cookie.CreationDate());
        match cookie.ExpiryDate() {
            Some(expiry) => {
                self.Bool(true);
                self.I64(expiry);
            }
            None => self.Bool(false),
        }
        self.I64(cookie.LastAccessDate());
        self.Bool(cookie.SecureAttribute());
        self.Bool(cookie.IsHttpOnly());
        self.U8(match cookie.SameSite() {
            CookieSameSite::Unspecified => 0,
            CookieSameSite::NoRestriction => 1,
            CookieSameSite::LaxMode => 2,
            CookieSameSite::StrictMode => 3,
        });
        self.U8(match cookie.SourceScheme() {
            CookieSourceScheme::NonSecure => 0,
            CookieSourceScheme::Secure => 1,
        });
        self.U16(cookie.SourcePort());
        self.U8(match cookie.SourceType() {
            CookieSourceType::HTTP => 0,
            CookieSourceType::Script => 1,
            CookieSourceType::Other => 2,
        });
    }
    fn Operation(&mut self, operation: &PendingOperation) {
        match operation {
            PendingOperation::Add(cookie) => {
                self.U8(OP_ADD);
                self.Cookie(cookie);
            }
            PendingOperation::UpdateLastAccessTime(cookie) => {
                self.U8(OP_UPDATE_ACCESS_TIME);
                self.Key(cookie);
                self.I64(cookie.LastAccessDate());
            }
            PendingOperation::Delete(cookie) => {
                self.U8(OP_DELETE);
                self.Key(cookie);
            }
        }
    }
}

fn EncodeBatch<'a>(operations: impl ExactSizeIterator<Item = &'a PendingOperation>) -> Vec<u8> {
    let mut encoder = Encoder { bytes: Vec::new() };
    encoder.U32(operations.len() as u32);
    for operation in operations {
        encoder.Operation(operation);
    }
    encoder.bytes
}

/// A decoding failure: the record is corrupt.
struct Corrupt;

type Decoded<T> = Result<T, Corrupt>;

struct Decoder<'a> {
    bytes: &'a [u8],
}

/// A decoded operation, applied to the rows on load.
enum StoredOperation {
    Add(CanonicalCookie),
    UpdateLastAccessTime(CookieKey, i64),
    Delete(CookieKey),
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
    fn U16(&mut self) -> Decoded<u16> {
        Ok(u16::from_le_bytes(self.Take(2)?.try_into().unwrap()))
    }
    fn U32(&mut self) -> Decoded<u32> {
        Ok(u32::from_le_bytes(self.Take(4)?.try_into().unwrap()))
    }
    fn I64(&mut self) -> Decoded<i64> {
        Ok(i64::from_le_bytes(self.Take(8)?.try_into().unwrap()))
    }
    fn Bool(&mut self) -> Decoded<bool> {
        match self.U8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Corrupt),
        }
    }
    fn Str(&mut self) -> Decoded<String> {
        let length = self.U32()? as usize;
        let bytes = self.Take(length)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| Corrupt)
    }
    fn Key(&mut self) -> Decoded<CookieKey> {
        Ok((self.Str()?, self.Str()?, self.Str()?))
    }
    fn Cookie(&mut self) -> Decoded<CanonicalCookie> {
        let (name, domain, path) = self.Key()?;
        let value = self.Str()?;
        let creation = self.I64()?;
        let expiry = if self.Bool()? { Some(self.I64()?) } else { None };
        let last_access = self.I64()?;
        let secure = self.Bool()?;
        let httponly = self.Bool()?;
        let same_site = match self.U8()? {
            0 => CookieSameSite::Unspecified,
            1 => CookieSameSite::NoRestriction,
            2 => CookieSameSite::LaxMode,
            3 => CookieSameSite::StrictMode,
            _ => return Err(Corrupt),
        };
        let source_scheme = match self.U8()? {
            0 => CookieSourceScheme::NonSecure,
            1 => CookieSourceScheme::Secure,
            _ => return Err(Corrupt),
        };
        let source_port = self.U16()?;
        let source_type = match self.U8()? {
            0 => CookieSourceType::HTTP,
            1 => CookieSourceType::Script,
            2 => CookieSourceType::Other,
            _ => return Err(Corrupt),
        };
        // MakeCookiesFromSQLStatement (:1006-1100) skips a row
        // CanonicalCookie::FromStorage rejects; a whole record is corrupt
        // here instead, as its rows were all written by this store.
        CanonicalCookie::FromStorage(
            name,
            value,
            domain,
            path,
            creation,
            expiry,
            last_access,
            secure,
            httponly,
            same_site,
            source_scheme,
            source_port,
            source_type,
        )
        .ok_or(Corrupt)
    }
    fn Operation(&mut self) -> Decoded<StoredOperation> {
        Ok(match self.U8()? {
            OP_ADD => StoredOperation::Add(self.Cookie()?),
            OP_UPDATE_ACCESS_TIME => {
                let key = self.Key()?;
                StoredOperation::UpdateLastAccessTime(key, self.I64()?)
            }
            OP_DELETE => StoredOperation::Delete(self.Key()?),
            _ => return Err(Corrupt),
        })
    }
    fn Batch(&mut self) -> Decoded<Vec<StoredOperation>> {
        let count = self.U32()? as usize;
        if count > self.bytes.len() {
            return Err(Corrupt);
        }
        let mut operations = Vec::with_capacity(count);
        for _ in 0..count {
            operations.push(self.Operation()?);
        }
        if !self.bytes.is_empty() {
            return Err(Corrupt);
        }
        Ok(operations)
    }
}

// ---- The background sequence's state ----

/// The store's database: the cookie file and the rows it holds
/// (SQLitePersistentStoreBackendBase's db_ and the cookies table).
struct Backend {
    /// `<profile>/Network/Cookies`.
    path: PathBuf,
    /// None until the file is opened by Load or created by the first
    /// commit.
    log: Option<AppendLog>,
    /// The rows the file holds once replayed.
    rows: HashMap<CookieKey, CanonicalCookie>,
}

impl Backend {
    /// The live rows as one batch of adds: a compaction's snapshot.
    fn Snapshot(&self) -> Vec<u8> {
        let operations: Vec<PendingOperation> =
            self.rows.values().cloned().map(PendingOperation::Add).collect();
        EncodeBatch(operations.iter())
    }

    fn Compact(&mut self) -> io::Result<()> {
        let snapshot = self.Snapshot();
        match self.log.as_mut() {
            Some(log) => log.Compact(MAGIC, &[snapshot.as_slice()]),
            None => Ok(()),
        }
    }

    /// Backend::LoadCookiesForKey(nullopt) -> LoadAndNotifyInBackground ->
    /// InitializeDatabase + ChainLoadCookies: open the file, replay it and
    /// return its unexpired persistent cookies.
    fn Load(&mut self) -> Vec<CanonicalCookie> {
        if self.log.is_none() {
            match fs::metadata(&self.path) {
                Ok(_) => self.Open(),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    eprintln!("rechrom-cookie-store-error\tload\t{}\t{error}", self.path.display())
                }
            }
        }
        // DeleteSessionCookiesOnStartup, and cookies that expired while
        // the browser was closed.
        let current = cookie_util::Now();
        let before = self.rows.len();
        self.rows.retain(|_, cookie| cookie.IsPersistent() && !cookie.IsExpired(current));
        let dropped = self.rows.len() != before;
        if self.log.as_ref().is_some_and(|log| dropped || log.NeedsCompaction(COMPACTION_MIN_BYTES)) {
            if let Err(error) = self.Compact() {
                eprintln!("rechrom-cookie-store-error\tcompact\t{}\t{error}", self.path.display());
            }
        }
        self.rows.values().cloned().collect()
    }

    /// Open the cookie file and replay its batches into the rows. A file
    /// that is not a cookie log is set aside (KillDatabase's razing of a
    /// corrupt database, sqlite_persistent_store_backend_base.cc:280-300).
    fn Open(&mut self) {
        let mut rows: HashMap<CookieKey, CanonicalCookie> = HashMap::new();
        let opened = AppendLog::Open(&self.path, MAGIC, 1, |payload| {
            let Ok(operations) = (Decoder { bytes: payload }).Batch() else {
                return false;
            };
            for operation in operations {
                match operation {
                    StoredOperation::Add(cookie) => {
                        rows.insert(cookie.StrictlyUniqueKey(), cookie);
                    }
                    StoredOperation::UpdateLastAccessTime(key, time) => {
                        if let Some(cookie) = rows.get_mut(&key) {
                            cookie.SetLastAccessDate(time);
                        }
                    }
                    StoredOperation::Delete(key) => {
                        rows.remove(&key);
                    }
                }
            }
            true
        });
        match opened {
            Ok((log, cut)) => {
                if cut > 0 {
                    eprintln!(
                        "rechrom-cookie-store-error\ttruncate\t{}\t{cut} bytes",
                        self.path.display()
                    );
                }
                self.log = Some(log);
                self.rows = rows;
            }
            Err(error) => {
                eprintln!("rechrom-cookie-store-error\topen\t{}\t{error}", self.path.display());
                if error.kind() == io::ErrorKind::InvalidData {
                    let mut aside = self.path.clone().into_os_string();
                    aside.push(".corrupt");
                    let _ = fs::rename(&self.path, aside);
                }
            }
        }
    }

    /// Backend::DoCommit: write `operations` as one batch and apply them to
    /// the rows. With `sync` the batch reaches the disk before this
    /// returns.
    fn DoCommit(&mut self, operations: &[PendingOperation], sync: bool) -> io::Result<()> {
        let batch = EncodeBatch(operations.iter());
        match self.log.as_mut() {
            Some(log) => log.Append(&batch, sync)?,
            None => {
                // The first commit creates the file (CreateDatabaseSchema),
                // written aside and renamed into place.
                if let Some(directory) = self.path.parent() {
                    fs::create_dir_all(directory)?;
                }
                self.log = Some(AppendLog::Create(&self.path, MAGIC, &[batch.as_slice()])?);
            }
        }
        for operation in operations {
            match operation {
                PendingOperation::Add(cookie) => {
                    self.rows.insert(cookie.StrictlyUniqueKey(), cookie.clone());
                }
                PendingOperation::UpdateLastAccessTime(cookie) => {
                    if let Some(row) = self.rows.get_mut(&cookie.StrictlyUniqueKey()) {
                        row.SetLastAccessDate(cookie.LastAccessDate());
                    }
                }
                PendingOperation::Delete(cookie) => {
                    self.rows.remove(&cookie.StrictlyUniqueKey());
                }
            }
        }
        if self.log.as_ref().is_some_and(|log| log.NeedsCompaction(COMPACTION_MIN_BYTES)) {
            self.Compact()?;
        }
        Ok(())
    }
}

/// The operations queued since the last commit (Backend's pending_ and
/// num_pending_, guarded by lock_), and the background sequence's timer.
#[derive(Default)]
struct PendingState {
    /// PendingOperationsMap: the queued operations of each row, in order.
    pending: HashMap<CookieKey, Vec<PendingOperation>>,
    /// The number of BatchOperation calls since the last commit, not the
    /// queue's length (:1265-1268), so progress is guaranteed.
    num_pending: usize,
    /// When the delayed Commit task posted for this batch runs.
    commit_at: Option<Instant>,
    /// A Commit task posted to run at once.
    commit_now: bool,
    /// Close was called: commit what is left and end the sequence.
    closed: bool,
}

struct Shared {
    state: Mutex<PendingState>,
    /// Wakes the background sequence for a posted Commit or Close.
    wake: Condvar,
    backend: Mutex<Backend>,
}

impl Shared {
    fn State(&self) -> MutexGuard<'_, PendingState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn Backend(&self) -> MutexGuard<'_, Backend> {
        self.backend.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// SQLitePersistentStoreBackendBase::Commit -> Backend::DoCommit: take
    /// the queued operations and write them as one batch. The backend lock
    /// is taken first, so batches reach the file in the order they were
    /// taken.
    fn Commit(&self, sync: bool) {
        let mut backend = self.Backend();
        let operations: Vec<PendingOperation> = {
            let mut state = self.State();
            state.num_pending = 0;
            std::mem::take(&mut state.pending).into_values().flatten().collect()
        };
        // Maybe an old timer fired or we are already Close()'ed.
        if operations.is_empty() {
            return;
        }
        if let Err(error) = backend.DoCommit(&operations, sync) {
            // RecordCookieCommitProblem: the batch is lost.
            eprintln!(
                "rechrom-cookie-store-error\tcommit\t{}\t{error}",
                backend.path.display()
            );
        }
    }

    /// The store's background task runner: runs the posted Commit tasks
    /// and, on Close, the final commit (DoCloseInBackground).
    fn RunBackgroundSequence(&self) {
        let mut state = self.State();
        loop {
            if state.closed {
                break;
            }
            let now = Instant::now();
            if state.commit_now || state.commit_at.is_some_and(|at| now >= at) {
                state.commit_now = false;
                state.commit_at = None;
                drop(state);
                self.Commit(false);
                state = self.State();
                continue;
            }
            state = match state.commit_at {
                Some(at) => {
                    self.wake
                        .wait_timeout(state, at - now)
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .0
                }
                None => self.wake.wait(state).unwrap_or_else(|poisoned| poisoned.into_inner()),
            };
        }
        drop(state);
        self.Commit(true);
    }
}

/// net::CookieMonster::PersistentCookieStore over the profile's cookie
/// file (net::SQLitePersistentCookieStore's role).
pub struct PersistentCookieStore {
    shared: Arc<Shared>,
    background: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for PersistentCookieStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PersistentCookieStore").finish_non_exhaustive()
    }
}

impl PersistentCookieStore {
    /// SQLitePersistentCookieStore's constructor: the store of the cookie
    /// file `path` (created on the first commit) with its background
    /// sequence (NetworkContext's background_task_runner, BLOCK_SHUTDOWN).
    pub fn new(path: &Path) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::new(PendingState::default()),
            wake: Condvar::new(),
            backend: Mutex::new(Backend {
                path: path.to_owned(),
                log: None,
                rows: HashMap::new(),
            }),
        });
        let sequence = shared.clone();
        let background = std::thread::Builder::new()
            .name("cookie-store".into())
            .spawn(move || sequence.RunBackgroundSequence())?;
        Ok(Self {
            shared,
            background: Some(background),
        })
    }

    /// PersistentCookieStore::Load: every cookie the file holds that is
    /// not yet expired. Called once, before the store's first use; it
    /// blocks its caller as CookieMonster's queued tasks wait for
    /// OnLoaded. (LoadCookiesForKey, the priority load of one key while
    /// the whole load runs in the background, has no use: the whole file
    /// is read at once.)
    pub fn Load(&self) -> Vec<CanonicalCookie> {
        self.shared.Backend().Load()
    }

    pub fn AddCookie(&self, cc: &CanonicalCookie) {
        self.BatchOperation(PendingOperation::Add(cc.clone()), cc);
    }

    pub fn UpdateCookieAccessTime(&self, cc: &CanonicalCookie) {
        self.BatchOperation(PendingOperation::UpdateLastAccessTime(cc.clone()), cc);
    }

    pub fn DeleteCookie(&self, cc: &CanonicalCookie) {
        self.BatchOperation(PendingOperation::Delete(cc.clone()), cc);
    }

    /// SQLitePersistentCookieStore::SetForceKeepSessionState: "This store
    /// never discards session-only cookies, so this call has no effect."
    pub fn SetForceKeepSessionState(&self) {}

    /// PersistentCookieStore::Flush: commit the queued operations and sync
    /// the file before returning (the completion callback's point).
    pub fn Flush(&self) {
        self.shared.Commit(true);
    }

    /// sqlite_persistent_cookie_store.cc:1221-1282 Backend::BatchOperation.
    fn BatchOperation(&self, operation: PendingOperation, cc: &CanonicalCookie) {
        let mut state = self.shared.State();
        // When queueing the operation, see if it overwrites any already
        // pending ones for the same row.
        let ops_for_key = state.pending.entry(cc.StrictlyUniqueKey()).or_default();
        match &operation {
            // A delete op makes all the previous ones irrelevant.
            PendingOperation::Delete(_) => ops_for_key.clear(),
            // If access timestamp is updated twice in a row, can dump the
            // earlier one.
            PendingOperation::UpdateLastAccessTime(_) => {
                if ops_for_key.last().is_some_and(PendingOperation::IsUpdateLastAccessTime) {
                    ops_for_key.pop();
                }
            }
            // Nothing special is done for adds, since if they're
            // overwriting, they'll be preceded by deletes anyway.
            PendingOperation::Add(_) => {}
        }
        ops_for_key.push(operation);
        state.num_pending += 1;
        if state.num_pending == 1 {
            // We've gotten our first entry for this batch, fire off the
            // timer.
            state.commit_at = Some(Instant::now() + kCommitInterval);
            self.shared.wake.notify_one();
        } else if state.num_pending == kCommitAfterBatchSize {
            // We've reached a big enough batch, fire off a commit now.
            state.commit_now = true;
            self.shared.wake.notify_one();
        }
    }
}

impl Drop for PersistentCookieStore {
    /// ~SQLitePersistentCookieStore -> Backend::Close: the background
    /// sequence commits what is left, then ends.
    fn drop(&mut self) {
        self.shared.State().closed = true;
        self.shared.wake.notify_one();
        if let Some(background) = self.background.take() {
            let _ = background.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use url::Url;

    fn cookie(url: &str, line: &str) -> CanonicalCookie {
        let url = Url::parse(url).unwrap();
        CanonicalCookie::Create(&url, line, cookie_util::Now(), None, CookieSourceType::HTTP).unwrap()
    }

    #[test]
    fn persists_coalesces_and_drops_session_and_expired_cookies() {
        let directory = std::env::temp_dir().join(format!("rechrom_cookie_store_{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        let path = directory.join("Network").join("Cookies");
        let kept = cookie("https://example.com/", "a=1; Max-Age=3600");
        let deleted = cookie("https://example.com/", "b=2; Max-Age=3600");
        let expiring = cookie("https://example.com/", "c=3; Max-Age=1");
        {
            let store = PersistentCookieStore::new(&path).unwrap();
            assert!(store.Load().is_empty());
            store.AddCookie(&kept);
            store.AddCookie(&deleted);
            store.AddCookie(&expiring);
            store.DeleteCookie(&deleted);
            // Session cookies never reach the store from CookieMonster;
            // one written anyway is dropped on load.
            store.AddCookie(&cookie("https://example.com/", "s=4"));
            store.Flush();
        }
        std::thread::sleep(Duration::from_millis(1100));
        let store = PersistentCookieStore::new(&path).unwrap();
        let loaded = store.Load();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].Name(), "a");
        assert_eq!(loaded[0].ExpiryDate(), kept.ExpiryDate());
        drop(store);
        let _ = fs::remove_dir_all(&directory);
    }
}
