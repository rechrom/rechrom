//! The profile's script code cache and each Page's binding to it
//! (content/browser/code_cache/generated_code_cache.cc and
//! code_cache_host_impl.cc).
//!
//! GeneratedCodeCache keeps engine-produced code keyed by the resource URL
//! and the top-level site (GetCacheKey: "_key" + url + " \n" + origin lock),
//! so one site cannot observe through cache timing what another site loaded.
//! Here it has two tiers: an in-memory LRU shared by every Page of the
//! profile (the renderer-side reuse Chromium gets from its isolate's
//! compilation cache across same-site navigations), and, when the profile
//! has a directory, a disk tier under `<profile>/Code Cache/js`
//! (StoragePartitionImpl's GeneratedCodeCacheContext path) with one file
//! per entry and least-recently-used eviction past its size budget, as the
//! simple disk_cache backend evicts.
//!
//! The disk tier writes full code only for a script seen before: the first
//! store of a URL keeps an empty marker, the next one the code. This is
//! V8CodeCache's timestamp-then-code policy (v8_code_cache.cc
//! GetCompileOptions: kProduceCodeCache only when a timestamp tag is
//! already cached), which keeps one-off scripts off the disk. The memory
//! tier keeps the code at once: the engine already serialized it to move it
//! off its compile thread, so keeping it costs no work.
//!
//! The engine verifies every entry (identity, kind, source hash, checksum);
//! this cache only stores and returns bytes.
use crate::MemoryAllocator;
use javascript::code_cache::{CachedCode, CodeCacheHost};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::Write as _,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::SystemTime,
};

/// The in-memory tier's budget.
const kMemoryCacheBytes: usize = 64 << 20;
/// One entry may take at most this share of the memory tier.
const kMaxMemoryEntryBytes: usize = kMemoryCacheBytes / 8;
/// The disk tier's budget, and the size eviction trims it back to.
const kDiskCacheBytes: u64 = 256 << 20;
const kDiskCacheTrimBytes: u64 = kDiskCacheBytes / 10 * 9;
/// The disk entry header: magic, then the key's length and bytes.
const kEntryMagic: &[u8; 4] = b"RCCE";

static GENERATED_CODE_CACHE: OnceLock<Arc<GeneratedCodeCache>> = OnceLock::new();

/// Select the fallback cache for standalone Pages before the first Page exists
/// (StoragePartitionImpl::Initialize creating the GeneratedCodeCacheContext
/// over `<profile>/Code Cache`): `Some(directory)` persists entries there
/// (`<profile>/Code Cache/js`), None keeps them in memory only (an
/// off-the-record or ephemeral profile). Returns false if a cache was
/// already in use.
pub fn InitializeCodeCache(directory: Option<PathBuf>) -> bool {
    GENERATED_CODE_CACHE
        .set(Arc::new(GeneratedCodeCache::new(directory, Default::default())))
        .is_ok()
}

/// Standalone Pages without an injected profile cache use this fallback; in memory unless the embedding chose a directory
/// (tests and `RenderHtml` never write to disk).
fn ProcessCodeCache() -> Arc<GeneratedCodeCache> {
    GENERATED_CODE_CACHE
        .get_or_init(|| Arc::new(GeneratedCodeCache::new(None, Default::default())))
        .clone()
}

/// GeneratedCodeCache::GetCacheKey: the resource URL without its fragment,
/// then the top-level site.
fn CacheKey(url: &str, top_level_site: &str) -> String {
    let url = url.split('#').next().unwrap_or(url);
    format!("_key{url} \n{top_level_site}")
}

/// The top-level site a Page's code cache entries are partitioned by
/// (net::SchemefulSite of the main frame's origin). Only http(s) top-level
/// documents use the cache, as GeneratedCodeCache refuses opaque and
/// non-network origin locks.
fn TopLevelSite(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let scheme = parsed.scheme();
    if !matches!(scheme, "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?;
    let site = weborigin::security::DomainAndRegistry(host).unwrap_or(host);
    Some(format!("{scheme}://{site}"))
}

/// One Page's CodeCacheHost (CodeCacheHostImpl): the profile cache seen
/// through the Page's current top-level site, which the Page updates at
/// each main-frame commit.
pub(super) struct PageCodeCacheHost {
    cache: Arc<GeneratedCodeCache>,
    top_level_site: Mutex<Option<String>>,
}

impl PageCodeCacheHost {
    pub(super) fn new(cache: Option<Arc<GeneratedCodeCache>>) -> Self {
        Self {
            cache: cache.unwrap_or_else(ProcessCodeCache),
            top_level_site: Mutex::new(None),
        }
    }

    /// The main frame committed a Document at `url`: later entries belong
    /// to its site.
    pub(super) fn DidCommitMainFrameDocument(&self, url: &str) {
        *self.top_level_site.lock().unwrap_or_else(|e| e.into_inner()) = TopLevelSite(url);
    }

    fn Key(&self, url: &str) -> Option<String> {
        let site = self.top_level_site.lock().unwrap_or_else(|e| e.into_inner());
        site.as_deref().map(|site| CacheKey(url, site))
    }
}

impl CodeCacheHost for PageCodeCacheHost {
    fn allocator(&self) -> MemoryAllocator {
        self.cache.allocator.clone()
    }

    fn FetchCachedCode(&self, url: &str) -> Option<CachedCode> {
        let key = self.Key(url)?;
        self.cache.Fetch(&key)
    }

    fn DidGenerateCacheableCode(&self, url: &str, data: CachedCode) {
        if let Some(key) = self.Key(url) {
            self.cache.Store(key, data);
        }
    }

    fn ClearCodeCacheEntry(&self, url: &str) {
        if let Some(key) = self.Key(url) {
            self.cache.Remove(&key);
        }
    }
}

/// GeneratedCodeCache: the memory tier over the optional disk tier.
pub struct GeneratedCodeCache {
    allocator: MemoryAllocator,
    memory: Mutex<MemoryCache>,
    disk: Option<DiskCache>,
}

impl GeneratedCodeCache {
    pub fn new(directory: Option<PathBuf>, allocator: MemoryAllocator) -> Self {
        Self {
            allocator,
            memory: Mutex::new(MemoryCache::default()),
            disk: directory.map(|directory| DiskCache {
                directory: directory.join("js"),
                index: Mutex::new(None),
            }),
        }
    }

    fn memory(&self) -> std::sync::MutexGuard<'_, MemoryCache> {
        self.memory.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// GeneratedCodeCache::FetchEntry.
    fn Fetch(&self, key: &str) -> Option<CachedCode> {
        if let Some(data) = self.memory().Get(key) {
            return Some(data);
        }
        let data = self.disk.as_ref()?.Read(key, &self.allocator)?;
        self.memory().Put(key.to_owned(), data.clone());
        Some(data)
    }

    /// GeneratedCodeCache::WriteEntry.
    fn Store(&self, key: String, data: CachedCode) {
        if let Some(disk) = &self.disk {
            if disk.Contains(&key) {
                disk.Write(&key, &data);
            } else {
                // First sighting: only the marker (V8CodeCache's timestamp).
                disk.Write(&key, &[]);
            }
        }
        self.memory().Put(key, data);
    }

    /// GeneratedCodeCache::DeleteEntry.
    fn Remove(&self, key: &str) {
        self.memory().Remove(key);
        if let Some(disk) = &self.disk {
            disk.Remove(key);
        }
    }
}

#[derive(Default)]
struct MemoryCache {
    entries: HashMap<String, (CachedCode, u64)>,
    /// Use order: tick -> key, oldest first.
    order: BTreeMap<u64, String>,
    tick: u64,
    bytes: usize,
}

impl MemoryCache {
    fn Get(&mut self, key: &str) -> Option<CachedCode> {
        self.tick += 1;
        let tick = self.tick;
        let (data, used) = self.entries.get_mut(key)?;
        let previous = std::mem::replace(used, tick);
        let data = data.clone();
        if let Some(key) = self.order.remove(&previous) {
            self.order.insert(tick, key);
        }
        Some(data)
    }

    fn Put(&mut self, key: String, data: CachedCode) {
        self.Remove(&key);
        if data.is_empty() || data.len() > kMaxMemoryEntryBytes {
            return;
        }
        self.tick += 1;
        self.bytes += data.len();
        self.order.insert(self.tick, key.clone());
        self.entries.insert(key, (data, self.tick));
        while self.bytes > kMemoryCacheBytes {
            let Some((_, oldest)) = self.order.pop_first() else {
                break;
            };
            if let Some((data, _)) = self.entries.remove(&oldest) {
                self.bytes -= data.len();
            }
        }
    }

    fn Remove(&mut self, key: &str) {
        if let Some((data, used)) = self.entries.remove(key) {
            self.bytes -= data.len();
            self.order.remove(&used);
        }
    }
}

/// The disk tier: `<profile>/Code Cache/js/<sha256(key)>`, each file the
/// header (magic, key) and the entry; an empty entry is a marker.
struct DiskCache {
    directory: PathBuf,
    /// File name -> (size, last use), scanned on first use.
    index: Mutex<Option<DiskIndex>>,
}

#[derive(Default)]
struct DiskIndex {
    files: HashMap<String, (u64, SystemTime)>,
    bytes: u64,
}

impl DiskIndex {
    fn Set(&mut self, name: String, size: u64, used: SystemTime) {
        if let Some((previous, _)) = self.files.insert(name, (size, used)) {
            self.bytes -= previous;
        }
        self.bytes += size;
    }

    fn Unset(&mut self, name: &str) {
        if let Some((size, _)) = self.files.remove(name) {
            self.bytes -= size;
        }
    }
}

static TEMPORARY_FILES: AtomicU64 = AtomicU64::new(0);

impl DiskCache {
    fn FileName(key: &str) -> String {
        javascript::code_cache::HashSource(key)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// The index, scanned from the directory on first use (the simple
    /// backend's index load). Leftover temporary files are removed.
    fn WithIndex<R>(&self, f: impl FnOnce(&mut DiskIndex) -> R) -> R {
        let mut index = self.index.lock().unwrap_or_else(|e| e.into_inner());
        let index = index.get_or_insert_with(|| {
            let mut index = DiskIndex::default();
            if let Ok(entries) = fs::read_dir(&self.directory) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let Ok(metadata) = entry.metadata() else {
                        continue;
                    };
                    if !metadata.is_file() {
                        continue;
                    }
                    if name.contains(".tmp") {
                        let _ = fs::remove_file(entry.path());
                        continue;
                    }
                    let used = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    index.Set(name, metadata.len(), used);
                }
            }
            index
        });
        f(index)
    }

    fn Contains(&self, key: &str) -> bool {
        let name = Self::FileName(key);
        self.WithIndex(|index| index.files.contains_key(&name))
    }

    fn Read(&self, key: &str, allocator: &MemoryAllocator) -> Option<CachedCode> {
        let name = Self::FileName(key);
        if !self.WithIndex(|index| index.files.contains_key(&name)) {
            return None;
        }
        let mut trace = browser_tracing::span("javascript", "CodeCacheDiskRead");
        let path = self.directory.join(&name);
        let bytes = fs::read(&path).ok()?;
        trace.set("file_bytes", bytes.len() as f64);
        let header = 4 + 4 + key.len();
        if bytes.len() < header
            || &bytes[..4] != kEntryMagic
            || u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize != key.len()
            || &bytes[8..header] != key.as_bytes()
        {
            return None;
        }
        let now = SystemTime::now();
        // The entry's last use survives the session as its file time.
        if let Ok(file) = fs::OpenOptions::new().write(true).open(&path) {
            let _ = file.set_modified(now);
        }
        self.WithIndex(|index| index.Set(name, bytes.len() as u64, now));
        let data = &bytes[header..];
        (!data.is_empty()).then(|| Arc::new(data.to_vec_in(allocator.clone())))
    }

    fn Write(&self, key: &str, data: &[u8]) {
        let mut trace = browser_tracing::span("javascript", "CodeCacheDiskWrite");
        trace.set("entry_bytes", data.len() as f64);
        let name = Self::FileName(key);
        let path = self.directory.join(&name);
        let temporary = self.directory.join(format!(
            "{name}.tmp{}-{}",
            std::process::id(),
            TEMPORARY_FILES.fetch_add(1, Ordering::Relaxed)
        ));
        let written = fs::create_dir_all(&self.directory)
            .and_then(|()| {
                let mut file = fs::File::create(&temporary)?;
                file.write_all(kEntryMagic)?;
                file.write_all(&(key.len() as u32).to_le_bytes())?;
                file.write_all(key.as_bytes())?;
                file.write_all(data)?;
                Ok(())
            })
            .and_then(|()| fs::rename(&temporary, &path));
        if written.is_err() {
            let _ = fs::remove_file(&temporary);
            return;
        }
        let size = (4 + 4 + key.len() + data.len()) as u64;
        let evicted = self.WithIndex(|index| {
            index.Set(name, size, SystemTime::now());
            if index.bytes <= kDiskCacheBytes {
                return Vec::new();
            }
            // Evict least recently used entries back under the trim size.
            let mut files = index
                .files
                .iter()
                .map(|(name, &(size, used))| (used, size, name.clone()))
                .collect::<Vec<_>>();
            files.sort();
            let mut evicted = Vec::new();
            let mut bytes = index.bytes;
            for (_, size, name) in files {
                if bytes <= kDiskCacheTrimBytes {
                    break;
                }
                bytes -= size;
                evicted.push(name);
            }
            for name in &evicted {
                index.Unset(name);
            }
            evicted
        });
        for name in evicted {
            let _ = fs::remove_file(self.directory.join(name));
        }
    }

    fn Remove(&self, key: &str) {
        let name = Self::FileName(key);
        self.WithIndex(|index| index.Unset(&name));
        let _ = fs::remove_file(self.directory.join(name));
    }
}
