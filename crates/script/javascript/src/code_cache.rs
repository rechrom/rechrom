//! The script code cache: Blink's V8 code cache in this engine's shape.
//!
//! Chromium (bindings/core/v8/v8_code_cache.cc, core/loader/resource/
//! script_resource.cc, platform/loader/fetch/cached_metadata.h,
//! content/browser/code_cache/generated_code_cache.cc) keeps the compiled
//! code of network scripts in a browser-side cache keyed by the resource URL
//! and the top-level site, and consumes it on a later load instead of
//! compiling. Here the compile-only background worker already serializes
//! QuickJS bytecode (JS_WriteObject) to move it to the realm owner, so the
//! same bytes are what the cache keeps:
//!
//! - produce: after a background compile of an external script, the worker
//!   hands the serialized entry to the embedder's `CodeCacheHost`
//!   (DidGenerateCacheableCode);
//! - consume: before compiling, the worker asks the host (FetchCachedCode),
//!   verifies the entry's engine identity, script kind and the SHA-256 of
//!   the current source text (CachedMetadata's source hash, as V8's
//!   kCodeCacheWithHashing does for responses without a response time), and
//!   uses the bytecode instead of compiling. Any mismatch or read failure
//!   compiles as before, and the fresh entry replaces the stale one.
//!
//! Inline scripts never reach the cache (ScriptSourceLocationType::kInline:
//! they have no resource), and only http(s) resources take part
//! (GeneratedCodeCache::IsAllowedToCache / ShouldUseIsolatedCodeCache).
use memory_allocator::MemoryAllocator;
use sha2::{Digest, Sha256};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

/// Immutable once shared. The payload keeps its allocator across cache hits,
/// eviction and worker handoff, without copying it into a second allocation.
pub type CachedCode = Arc<Vec<u8, MemoryAllocator>>;

/// The embedder's code cache for one Page (blink::mojom::CodeCacheHost as
/// CodeCacheHostImpl binds it for a frame's process and top-level site).
/// Called on compile worker threads and the realm owner; implementations
/// partition entries by the Page's top-level site themselves, as
/// GeneratedCodeCache keys by URL and origin lock.
// Kept: blink::mojom::CodeCacheHost, impl in browser
pub trait CodeCacheHost: Send + Sync {
    fn allocator(&self) -> MemoryAllocator;
    /// CodeCacheHost::FetchCachedCode(kJavascript, url).
    fn FetchCachedCode(&self, url: &str) -> Option<CachedCode>;
    /// CodeCacheHost::DidGenerateCacheableCode(kJavascript, url, data).
    fn DidGenerateCacheableCode(&self, url: &str, data: CachedCode);
    /// CodeCacheHost::ClearCodeCacheEntry(kJavascript, url): the entry was
    /// rejected by the engine (V8CodeCache's rejected-cache path).
    fn ClearCodeCacheEntry(&self, url: &str);
}

/// GeneratedCodeCache's scheme check: only http(s) resources are cached.
pub fn IsCacheableScriptURL(url: &str) -> bool {
    let lower = |prefix: &str| {
        url.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    };
    lower("https://") || lower("http://")
}

/// The kind of compiled value an entry holds; a URL fetched once as a
/// classic script and once as a module never shares bytecode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CachedScriptKind {
    Classic = 1,
    Module = 2,
}

/// SHA-256 of the script's source text (CachedMetadata's source hash).
pub type SourceHash = [u8; 32];

pub fn HashSource(source: &str) -> SourceHash {
    Sha256::digest(source.as_bytes()).into()
}

// Entry layout (CachedMetadata: a typed header, then the engine payload):
//   magic "RQJC" | format u32 | identity len u16 | identity bytes | kind u8
//   | source hash [32] | call-site count u32 | (u64 call, u64 start)*
//   | bytecode len u64 | bytecode | SHA-256 of everything before [32]
const MAGIC: &[u8; 4] = b"RQJC";
/// Bumped when this layout, or how the embedding hydrates the bytecode
/// (adapter.rs hydrate_*), changes.
const FORMAT_VERSION: u32 = 1;

/// A verified entry's payload.
pub struct CachedScript<'a> {
    pub call_sites: Vec<(usize, usize)>,
    pub bytecode: &'a [u8],
}

/// Serialize a freshly compiled script (V8CodeCache::GenerateFullCodeCache).
pub fn SerializeCachedScript(
    kind: CachedScriptKind,
    source_hash: &SourceHash,
    call_sites: &[(usize, usize)],
    bytecode: &[u8],
) -> Vec<u8> {
    serialize_in(kind, source_hash, call_sites, bytecode, std::alloc::Global)
}

pub(crate) fn serialize_in<A: std::alloc::Allocator>(
    kind: CachedScriptKind,
    source_hash: &SourceHash,
    call_sites: &[(usize, usize)],
    bytecode: &[u8],
    allocator: A,
) -> Vec<u8, A> {
    let identity = quickjs::JS_BYTECODE_IDENTITY.as_bytes();
    let mut out = Vec::with_capacity_in(
        4 + 4 + 2 + identity.len() + 1 + 32 + 4 + call_sites.len() * 16 + 8 + bytecode.len() + 32,
        allocator,
    );
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    out.extend_from_slice(&(identity.len() as u16).to_le_bytes());
    out.extend_from_slice(identity);
    out.push(kind as u8);
    out.extend_from_slice(source_hash);
    out.extend_from_slice(&(call_sites.len() as u32).to_le_bytes());
    for &(call, start) in call_sites {
        out.extend_from_slice(&(call as u64).to_le_bytes());
        out.extend_from_slice(&(start as u64).to_le_bytes());
    }
    out.extend_from_slice(&(bytecode.len() as u64).to_le_bytes());
    out.extend_from_slice(bytecode);
    let checksum: [u8; 32] = Sha256::digest(&out).into();
    out.extend_from_slice(&checksum);
    out
}

/// Verify and read an entry (V8CodeCache::ConsumeCodeCache's sanity check:
/// version/flag hash, source hash, checksum). None rejects the entry.
pub fn DeserializeCachedScript<'a>(
    data: &'a [u8],
    kind: CachedScriptKind,
    source_hash: &SourceHash,
) -> Option<CachedScript<'a>> {
    if data.len() < 32 {
        return None;
    }
    let (body, checksum) = data.split_at(data.len() - 32);
    let mut reader = Reader(body);
    if reader.take(4)? != MAGIC
        || u32::from_le_bytes(reader.take(4)?.try_into().ok()?) != FORMAT_VERSION
    {
        return None;
    }
    let identity_len = u16::from_le_bytes(reader.take(2)?.try_into().ok()?) as usize;
    if reader.take(identity_len)? != quickjs::JS_BYTECODE_IDENTITY.as_bytes()
        || reader.take(1)?[0] != kind as u8
        || reader.take(32)? != source_hash
    {
        return None;
    }
    let count = u32::from_le_bytes(reader.take(4)?.try_into().ok()?) as usize;
    if count > reader.0.len() / 16 {
        return None;
    }
    let mut call_sites = Vec::with_capacity(count);
    for _ in 0..count {
        let call = u64::from_le_bytes(reader.take(8)?.try_into().ok()?);
        let start = u64::from_le_bytes(reader.take(8)?.try_into().ok()?);
        call_sites.push((usize::try_from(call).ok()?, usize::try_from(start).ok()?));
    }
    let len = usize::try_from(u64::from_le_bytes(reader.take(8)?.try_into().ok()?)).ok()?;
    let bytecode = reader.take(len)?;
    if !reader.0.is_empty() || bytecode.is_empty() {
        return None;
    }
    // Last: the integrity check reads every byte, so cheaper rejections
    // (another engine build, a changed script) come first.
    let digest: [u8; 32] = Sha256::digest(body).into();
    if digest.as_slice() != checksum {
        return None;
    }
    Some(CachedScript {
        call_sites,
        bytecode,
    })
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        if self.0.len() < len {
            return None;
        }
        let (head, tail) = self.0.split_at(len);
        self.0 = tail;
        Some(head)
    }
}

/// Process-wide code cache counters, reported with every cache event under
/// the `javascript` trace category (V8's code cache histograms:
/// V8.CodeCacheRejectReason, the consume/produce counts and sizes).
struct CodeCacheCounters {
    hits: AtomicU64,
    misses: AtomicU64,
    rejected: AtomicU64,
    produced: AtomicU64,
    consumed_bytes: AtomicU64,
    produced_bytes: AtomicU64,
}

static COUNTERS: CodeCacheCounters = CodeCacheCounters {
    hits: AtomicU64::new(0),
    misses: AtomicU64::new(0),
    rejected: AtomicU64::new(0),
    produced: AtomicU64::new(0),
    consumed_bytes: AtomicU64::new(0),
    produced_bytes: AtomicU64::new(0),
};

#[derive(Clone, Copy, Debug)]
pub(crate) enum CodeCacheEvent {
    /// A verified entry replaced the compile.
    Hit { bytes: usize },
    /// No entry for the URL.
    Miss,
    /// An entry existed but failed verification or hydration.
    Rejected,
    /// A compile produced an entry.
    Produced { bytes: usize },
}

pub(crate) fn RecordCodeCacheEvent(event: CodeCacheEvent) {
    let c = &COUNTERS;
    let (name, bytes) = match event {
        CodeCacheEvent::Hit { bytes } => {
            c.hits.fetch_add(1, Ordering::Relaxed);
            c.consumed_bytes.fetch_add(bytes as u64, Ordering::Relaxed);
            ("CodeCacheHit", bytes)
        }
        CodeCacheEvent::Miss => {
            c.misses.fetch_add(1, Ordering::Relaxed);
            ("CodeCacheMiss", 0)
        }
        CodeCacheEvent::Rejected => {
            c.rejected.fetch_add(1, Ordering::Relaxed);
            ("CodeCacheRejected", 0)
        }
        CodeCacheEvent::Produced { bytes } => {
            c.produced.fetch_add(1, Ordering::Relaxed);
            c.produced_bytes.fetch_add(bytes as u64, Ordering::Relaxed);
            ("CodeCacheProduced", bytes)
        }
    };
    let load = |counter: &AtomicU64| counter.load(Ordering::Relaxed) as f64;
    browser_tracing::instant(
        "javascript",
        name,
        &[
            ("bytes", bytes as f64),
            ("total_hits", load(&c.hits)),
            ("total_misses", load(&c.misses)),
            ("total_rejected", load(&c.rejected)),
            ("total_produced", load(&c.produced)),
            ("total_consumed_bytes", load(&c.consumed_bytes)),
            ("total_produced_bytes", load(&c.produced_bytes)),
        ],
    );
}

