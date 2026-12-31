//! WorkerGlobalScope / DedicatedWorkerGlobalScope (core/workers/
//! worker_global_scope.cc, dedicated_worker_global_scope.cc at 6c1d401f):
//! the realm global host of a worker's own runtime, on the worker thread.
//!
//! [`WorkerGlobalScopeState`] is the global scope's native state: its URL
//! (WorkerGlobalScope::Url, the response URL once the main script loaded),
//! name, closing flag (WorkerGlobalScope::close), DOMTimers
//! ([`WorkerTimers`], DOMTimerCoordinator), fetches in flight, the worker's
//! transport and its DedicatedWorkerObjectProxy. [`DedicatedWorkerGlobalScope`]
//! is the `JavaScriptHostBindings` the runtime installs as the realm's
//! global: its native members (`__worker*`) are captured by the bootstrap
//! script (`worker_global_scope.js`), which installs the [Exposed=Worker]
//! interfaces over them. Every native member runs as a prepared
//! continuation, outside the host's borrow, because serialization,
//! importScripts and promise resolution run author code.
//!
//! The [Exposed=(Window,Worker)] interfaces whose Window bindings are bound
//! to the Window's wrapper store (Blob, MessageChannel / MessagePort,
//! AbortController, XMLHttpRequest, TextDecoder) are installed by the
//! bootstrap over the native halves they share with the Window where the
//! native half is store-independent: TextDecoder runs the Window's
//! `encoding::TextDecoderOwner` codec, blob: URLs register in the same
//! BlobURLRegistry as the parent's PublicURLManager, MessagePorts are
//! cross-thread pipes (`cross_thread_port`), fetch() / XMLHttpRequest /
//! importScripts / module scripts load through the worker's own transport
//! (its WorkerFetchContext). scheduler, navigator.locks / permissions /
//! storage share the Window's native logic (`worker_platform`): Web Locks
//! requests join the same process-wide lock table as the Windows'.

use crate::broadcast_channel::{BroadcastConnection, BroadcastKey};
use crate::encoding::TextDecoderOwner;
use crate::workers::cross_thread_port::{CrossThreadPortEnd, CrossThreadPortMessage, PortWake};
use crate::workers::messaging_proxy::{
    CrossThreadSourceLocation, DedicatedWorkerObjectProxy, TransferableMessage,
};
#[cfg(rechrom_stream_pipes)]
use crate::workers::worker_compression::{CompressionCodec, ParseFormat};
use crate::workers::worker_network::{WorkerChannelHost, WorkerNetworkChannels};
use crate::workers::worker_platform::WorkerLockClient;
use crate::workers::worker_script_loader;
use crate::workers::worker_task_queue::WorkerTaskQueue;
use crate::workers::worker_canvas::WorkerCanvases;
use crate::workers::worker_url_pattern::WorkerURLPatterns;
use crate::network_channels::ChannelContext;
use interaction::fileapi::{BlobData, BlobURLRegistry, MappingStatus};
use javascript::javascript_runtime::{
    HostArgumentPolicy, HostCall, HostContinuation, HostMethodRef, HostObjectId, HostOperation,
    HostResult, HostValue, JavaScriptExceptionKind, JavaScriptFunction, JavaScriptHostBindings,
    JavaScriptHostRuntime, JavaScriptNull,
};
use loader::fetch::xhr_transport::{
    XMLHttpRequestData, XMLHttpRequestOperation, XMLHttpRequestTransport, XMLHttpResponseData,
};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use url::{quirks, Url};
use webapi_bindings::idl::{IDLException, IDLExceptionData};
use webapi_bindings::web_crypto::PendingCryptoOperation;
use webapi_bindings::webcrypto::{self, CryptoProvider};
use weborigin::security::StorageKey;

/// The worker realm's bootstrap (the [Exposed=Worker] interfaces).
/// The bootstrap parts evaluated after it in the same script: each is an
/// IIFE over `__workerInternals` (the shared helpers worker_global_scope.js
/// publishes), and the last removes that slot.
const BOOTSTRAP_START: &str = concat!(
    include_str!("worker_global_scope.js"),
    "\n(() => {\n",
    include_str!("worker_streams.js"),
    "\n",
);
const BOOTSTRAP_AFTER_STREAMS: &str = concat!(
    "})();\n",
    include_str!("worker_fileapi_messaging.js"),
    "\n",
    include_str!("worker_network.js"),
    "\n",
    include_str!("worker_platform.js"),
    "\n",
    "(() => {\n'use strict';\n",
);

/// The bootstrap: its parts, SubtleCrypto and CryptoKey (modules/crypto,
/// [Exposed=(Window,Worker)], `webapi_bindings::web_crypto`) over the
/// `__workerWebCrypto` native, and the end part. Crypto.subtle is
/// [SecureContext]: it follows the scope's isSecureContext.
pub(super) fn BootstrapSource(params: &WorkerGlobalScopeParams) -> Arc<str> {
    use webapi_bindings::bootstrap::{CanvasModules, DOM_GEOMETRY_AVAILABLE};
    use std::sync::{Mutex, OnceLock};
    // Cache only combinations that have actually been requested. A worker
    // must never inherit another profile's exposed constructors or clone tags.
    type Key = (CanvasModules, bool, bool, bool, bool);
    static SOURCES: OnceLock<Mutex<HashMap<Key, Arc<str>>>> = OnceLock::new();
    let pattern = crate::url_pattern::AVAILABLE && params.url_pattern;
    let crypto = params.crypto.is_some();
    let pipes = crate::streams::PIPES_AVAILABLE && params.stream_pipes;
    let geometry = DOM_GEOMETRY_AVAILABLE && params.dom_geometry;
    let canvas = params.canvas_modules;
    let key = (canvas, geometry, pipes, pattern, crypto);
    let sources = SOURCES.get_or_init(Default::default);
    if let Some(source) = sources.lock().unwrap().get(&key) {
        return source.clone();
    }
    let mut source = String::from(BOOTSTRAP_START);
    #[cfg(rechrom_stream_pipes)]
    if pipes {
        source.push_str(include_str!("worker_stream_pipes.js"));
    }
    source.push_str(BOOTSTRAP_AFTER_STREAMS);
    source.push_str(&format!(
        "const hasImageData = {}, hasImageBitmap = {}, hasOffscreen = {};\n",
        canvas.image_data, canvas.image_bitmap, canvas.offscreen,
    ));
    source.push_str(include_str!("worker_canvas.js"));
    if CanvasModules::AVAILABLE.image_data && canvas.image_data {
        source.push_str(include_str!("worker_image_data.js"));
    }
    if CanvasModules::AVAILABLE.image_bitmap && canvas.image_bitmap {
        source.push_str(include_str!("worker_image_bitmap.js"));
    }
    if CanvasModules::AVAILABLE.offscreen && canvas.offscreen {
        source.push_str(include_str!("worker_offscreen_canvas.js"));
    }
    if CanvasModules::AVAILABLE.encoding && canvas.encoding {
        source.push_str(include_str!("worker_canvas_encoding.js"));
    }
    source.push_str(include_str!("worker_canvas_bindings.js"));
    if geometry {
        source.push_str(include_str!("worker_dom_geometry.js"));
    }
    if CanvasModules::AVAILABLE.drawing && canvas.drawing {
        source.push_str(include_str!("worker_canvas_2d.js"));
    }
    source.push_str("})();\n");
    if crate::url_pattern::AVAILABLE && pattern {
        source.push_str(include_str!("worker_url_pattern.js"));
        source.push('\n');
    }
    if crypto {
        source.push_str(&format!(
            "(() => {{\n'use strict';\nconst native = globalThis.__workerWebCrypto;\ndelete globalThis.__workerWebCrypto;\nconst secure = globalThis.isSecureContext === true;\n({source})(globalThis, native, () => secure);\n}})();\n",
            source = webapi_bindings::web_crypto::SUBTLE_CRYPTO_SOURCE,
        ));
    }
    source.push_str(include_str!("worker_parts_end.js"));
    sources.lock().unwrap().entry(key).or_insert_with(|| source.into()).clone()
}

#[cfg(rechrom_stream_pipes)]
struct WorkerCompression {
    codecs: RefCell<foundation::IdMap<u64, CompressionCodec>>,
    next_id: Cell<u64>,
    gzip_os_code: u8,
}

#[cfg(rechrom_stream_pipes)]
impl WorkerCompression {
    const NATIVES: &[&str] = &[
        "__workerCompressionCreate",
        "__workerCompressionTransform",
        "__workerCompressionFlush",
        "__workerCompressionRelease",
    ];

    fn Invoke(&self, member: &str, args: &[HostValue], runtime: &mut dyn JavaScriptHostRuntime) -> HostResult {
        let argument = |index: usize| args.get(index).cloned().unwrap_or_default();
        match member {
            // CompressionStream / DecompressionStream constructors
            // (compression_stream.cc / decompression_stream.cc Create): (format,
            // decompress) -> transformer id, or the TypeError of an unknown
            // format.
            "__workerCompressionCreate" => {
                let format = match Text(runtime, &argument(0)) {
                    Ok(text) => text,
                    Err(error) => return error,
                };
                let decompress = matches!(args.get(1), Some(HostValue::Boolean(true)));
                let Some(parsed) = ParseFormat(&format) else {
                    return HostResult::Failure(
                        JavaScriptExceptionKind::kTypeError,
                        format!("Unsupported compression format: '{format}'"),
                    );
                };
                let id = self.next_id.get() + 1;
                self.next_id.set(id);
                self.codecs.borrow_mut()
                    .insert(id, CompressionCodec::new(parsed, decompress, self.gzip_os_code));
                Value(HostValue::Number(id as f64))
            }
            // DeflateTransformer / InflateTransformer::Transform (id, bytes) and
            // ::Flush (id): the output bytes, or the TypeError.
            "__workerCompressionTransform" | "__workerCompressionFlush" => {
                let id = Number(runtime, &argument(0));
                let mut compressors = self.codecs.borrow_mut();
                let Some(codec) = (id.is_finite()).then(|| compressors.get_mut(&(id as u64))).flatten() else {
                    return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
                };
                let output = if member == "__workerCompressionFlush" {
                    codec.Flush()
                } else {
                    let bytes: &[u8] = match args.get(1) {
                        Some(HostValue::Bytes(bytes)) => bytes,
                        _ => &[],
                    };
                    codec.Transform(bytes)
                };
                match output {
                    Ok(bytes) => Value(HostValue::Bytes(Arc::from(bytes))),
                    Err(message) => HostResult::Failure(JavaScriptExceptionKind::kTypeError, message),
                }
            }
            "__workerCompressionRelease" => {
                let id = Number(runtime, &argument(0));
                if id.is_finite() {
                    self.codecs.borrow_mut().remove(&(id as u64));
                }
                HostResult::default()
            }
            _ => HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation"),
        }
    }
}

/// The global host's native members, captured and removed by the bootstrap.
const NATIVES: &[&str] = &[
    "__workerPostMessage",
    "__workerClose",
    "__workerImportScripts",
    "__workerSetTimer",
    "__workerClearTimer",
    "__workerStructuredClone",
    "__workerFetch",
    "__workerExceptionInfo",
    "__workerForwardError",
    "__workerRegister",
    "__workerScopeInfo",
    "__workerLocationHref",
    "__workerNow",
    "__workerParseURL",
    "__workerSetURL",
    "__workerEncodeUTF8",
    "__workerDecodeUTF8",
    "__workerRandomBytes",
    "__workerFetchSync",
    "__workerChannelCreate",
    "__workerPortPostMessage",
    "__workerPortStart",
    "__workerPortClose",
    "__workerBlobURLCreate",
    "__workerBlobURLRevoke",
    "__workerTextDecoderCreate",
    "__workerTextDecoderDecode",
    "__workerTextDecoderRelease",
    "__workerBroadcastChannelCreate",
    "__workerBroadcastChannelPost",
    "__workerBroadcastChannelClose",
    // WebSocket and EventSource (`worker_network`).
    "__workerNetwork",
    // The scheduler, Web Locks, Permissions and StorageManager
    // (`worker_platform`).
    "__workerPlatform",
    // OffscreenCanvas, its contexts, ImageBitmap, Path2D and the worker's
    // animation frames (`worker_canvas`).
    "__workerCanvas",
];

/// How long a synchronous load (importScripts, a synchronous
/// XMLHttpRequest, the top-level module tree) waits between polls of the
/// transport (the worker is blocked meanwhile, as kRequestSynchronously).
const SYNCHRONOUS_POLL: Duration = Duration::from_millis(1);

/// WorkerOptions.type (mojom::blink::ScriptType of the worker's global
/// scope, WorkerGlobalScope::GetScriptType).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkerScriptType {
    Classic,
    Module,
}

pub use loader::network::FetchCredentialsMode as WorkerCredentials;

/// The worker's PublicURLManager store (core/fileapi/public_url_manager.cc
/// over the BlobURLStore of the worker's StorageKey): the parent's
/// BlobURLRegistry, shared across threads, and the storage key the worker
/// registers and resolves under (a dedicated worker's StorageKey is its
/// parent's).
#[derive(Clone)]
pub struct WorkerBlobURLStore {
    registry: Arc<BlobURLRegistry>,
    key: StorageKey,
}

impl WorkerBlobURLStore {
    pub fn new(registry: Arc<BlobURLRegistry>, key: StorageKey) -> Self {
        Self { registry, key }
    }
    /// PublicURLManager::Read (public_url_manager.cc): a cross-partition
    /// mapping is not readable.
    pub fn Read(&self, url: &str) -> Option<Arc<BlobData>> {
        match self.registry.IsUrlMapped(url, &self.key) {
            MappingStatus::CrossPartitionSameOriginFirstParty
            | MappingStatus::CrossPartitionSameOriginThirdParty => None,
            _ => self.registry.GetBlobFromURL(url),
        }
    }
    /// PublicURLManager::RegisterURL with `origin` (the worker's origin
    /// serialization, BlobURL::CreatePublicURL) and a random UUID.
    fn Register(&self, origin: &str, blob: Arc<BlobData>) -> String {
        let mut bytes = [0u8; 16];
        crate::window_fetch::RandomBytes(&mut bytes);
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let url = format!(
            "blob:{origin}/{}-{}-{}-{}-{}",
            &hex[0..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..32]
        );
        self.registry.AddUrlMapping(
            url.clone(),
            blob,
            self.key.clone(),
            self.key.Origin().clone(),
        );
        url
    }
    /// PublicURLManager::Revoke: only this origin's URLs.
    fn Revoke(&self, url: &str) -> bool {
        if !url.starts_with("blob:") || url.contains('#') {
            return false;
        }
        if self.registry.OriginForURL(url).as_ref() != Some(self.key.Origin()) {
            return false;
        }
        self.registry.RemoveUrlMapping(url, &self.key)
    }
}

/// One MessagePort of the worker (core/messaging/message_port.cc on the
/// worker thread): its pipe end and whether it started.
struct WorkerPort {
    end: CrossThreadPortEnd,
    started: bool,
}

/// One load of the worker's fetch context: finished at once (a data: or
/// blob: URL, or a failure) or in flight on the transport.
pub enum WorkerLoad {
    Complete(Result<XMLHttpResponseData, ()>),
    Pending(Box<dyn XMLHttpRequestOperation>),
}

// DOMTimer (core/frame/dom_timer.cc): nested timers beyond this level are
// clamped to the minimum interval, as the Window's DOMTimers are.
const MAX_TIMER_NESTING_LEVEL: u32 = 6;
const MINIMUM_NESTED_TIMER_INTERVAL_MS: f64 = 4.0;

/// A DOMTimer's handler: a function, or source text to evaluate.
#[derive(Clone)]
pub enum TimerHandler {
    Function(JavaScriptFunction),
    Source(String),
}

/// One installed DOMTimer of the worker.
#[derive(Clone)]
pub struct WorkerTimer {
    pub handler: TimerHandler,
    pub arguments: Vec<HostValue>,
    pub due: Instant,
    pub interval_ms: f64,
    pub repeating: bool,
    pub nesting_level: u32,
    /// The timer task's EnqueueOrder, taken when it becomes due
    /// (TaskQueueImpl::MoveReadyDelayedTasksToWorkQueue); None until then.
    pub enqueue_order: Option<u64>,
}

/// DOMTimerCoordinator of the worker global scope: the installed timers by
/// id with an exact deadline index.
#[derive(Default)]
pub struct WorkerTimers {
    next_id: i32,
    timers: HashMap<i32, WorkerTimer>,
    deadlines: BTreeSet<(Instant, i32)>,
    /// The nesting level of the firing timer (DOMTimer::Fired).
    pub nesting_level: u32,
}

impl WorkerTimers {
    /// DOMTimer::DOMTimer through DOMTimerCoordinator::InstallNewTimeout
    /// (dom_timer_coordinator.cc: ids are positive and wrap).
    pub fn Install(
        &mut self,
        handler: TimerHandler,
        arguments: Vec<HostValue>,
        timeout_ms: f64,
        repeating: bool,
    ) -> i32 {
        self.next_id = if self.next_id >= i32::MAX || self.next_id < 1 {
            1
        } else {
            self.next_id + 1
        };
        let id = self.next_id;
        let timeout = if timeout_ms.is_finite() {
            timeout_ms.clamp(0.0, 2147483647.0)
        } else {
            0.0
        };
        let nesting_level = self.nesting_level.saturating_add(1);
        let timeout = if nesting_level > MAX_TIMER_NESTING_LEVEL {
            timeout.max(MINIMUM_NESTED_TIMER_INTERVAL_MS)
        } else {
            timeout
        };
        let due = Instant::now() + Duration::from_secs_f64(timeout / 1000.0);
        if let Some(previous) = self.timers.insert(
            id,
            WorkerTimer {
                handler,
                arguments,
                due,
                interval_ms: timeout.max(1.0),
                repeating,
                nesting_level,
                enqueue_order: None,
            },
        ) {
            self.deadlines.remove(&(previous.due, id));
        }
        self.deadlines.insert((due, id));
        id
    }
    /// DOMTimer::RemoveByID.
    pub fn Remove(&mut self, id: i32) {
        if let Some(timer) = self.timers.remove(&id) {
            self.deadlines.remove(&(timer.due, id));
        }
    }
    pub fn NextDue(&self) -> Option<Instant> {
        self.deadlines.first().map(|&(due, _)| due)
    }
    /// The due timers without an EnqueueOrder yet, in due order: (due
    /// time, id). The worker loop orders them with its other task sources'
    /// newly due tasks ([`Self::SetEnqueueOrder`]).
    pub fn DueUnordered(&self, now: Instant) -> Vec<(Instant, i32)> {
        self.deadlines
            .iter()
            .take_while(|(due, _)| *due <= now)
            .filter(|(_, id)| self.timers.get(id).is_some_and(|timer| timer.enqueue_order.is_none()))
            .map(|&(due, id)| (due, id))
            .collect()
    }
    /// Give due timer `id` its EnqueueOrder.
    pub fn SetEnqueueOrder(&mut self, id: i32, order: u64) {
        if let Some(timer) = self.timers.get_mut(&id) {
            timer.enqueue_order.get_or_insert(order);
        }
    }
    /// The EnqueueOrder of the timer [`Self::TakeDue`] takes at `now` (the
    /// timer task queue's front task), if one is due.
    pub fn FrontOrder(&self, now: Instant) -> Option<u64> {
        let &(due, id) = self.deadlines.first()?;
        if due > now {
            return None;
        }
        Some(self.timers.get(&id)?.enqueue_order.unwrap_or(u64::MAX))
    }
    /// The earliest timer due at `now`; a repeating timer is rescheduled
    /// (with the nesting clamp) before its handler runs.
    pub fn TakeDue(&mut self, now: Instant) -> Option<WorkerTimer> {
        let &(due, id) = self.deadlines.first()?;
        if due > now {
            return None;
        }
        self.deadlines.remove(&(due, id));
        let mut timer = self.timers.get(&id)?.clone();
        if timer.repeating {
            timer.nesting_level = timer.nesting_level.saturating_add(1);
            if timer.nesting_level > MAX_TIMER_NESTING_LEVEL {
                timer.interval_ms = timer.interval_ms.max(MINIMUM_NESTED_TIMER_INTERVAL_MS);
            }
            let next = Instant::now() + Duration::from_secs_f64(timer.interval_ms / 1000.0);
            if let Some(stored) = self.timers.get_mut(&id) {
                stored.due = next;
                stored.interval_ms = timer.interval_ms;
                stored.nesting_level = timer.nesting_level;
                stored.enqueue_order = None;
            }
            self.deadlines.insert((next, id));
        } else {
            self.timers.remove(&id);
        }
        Some(timer)
    }
    /// The global scope's teardown stops its timers.
    pub fn Clear(&mut self) {
        self.timers.clear();
        self.deadlines.clear();
    }
}

/// A fetch() of the worker in flight (FetchManager::Loader over the
/// worker's transport): its promise's resolving functions.
struct PendingFetch {
    operation: Box<dyn XMLHttpRequestOperation>,
    resolve: JavaScriptFunction,
    reject: JavaScriptFunction,
    url: String,
}

/// A completed fetch() the worker loop settles in its own task.
pub struct FetchCompletion {
    resolve: JavaScriptFunction,
    reject: JavaScriptFunction,
    url: String,
    response: Result<XMLHttpResponseData, ()>,
}

/// GlobalScopeCreationParams: what the parent hands the worker thread.
pub struct WorkerGlobalScopeParams {
    pub(super) stream_pipes: bool,
    pub(super) dom_geometry: bool,
    pub(super) canvas_encoder: Option<canvas::canvas_async_blob_creator::CanvasEncoder>,
    pub(super) canvas_modules: webapi_bindings::bootstrap::CanvasModules,
    pub(super) url_pattern: bool,
    pub(super) crypto: Option<Arc<dyn CryptoProvider>>,
    pub(super) images: Option<Arc<dyn image_decoders::ImageProvider>>,
    pub(super) settings: loader::fetch::FetchClientSettings,
    pub url: Url,
    pub name: String,
    pub user_agent: String,
    pub navigator_platform: String,
    pub gzip_os_code: u8,
    pub hardware_concurrency: u32,
    /// The parent Document's URL (the worker's referrer).
    pub referrer: String,
    /// The parent's secure context state (isSecureContext).
    pub secure_context: bool,
    /// WorkerOptions.type.
    pub script_type: WorkerScriptType,
    /// WorkerOptions.credentials (the module tree's credentials mode).
    pub credentials: WorkerCredentials,
    /// The Blob URL store shared with the parent (None for an opaque-origin
    /// worker).
    pub blob_urls: Option<WorkerBlobURLStore>,
}

/// WorkerGlobalScope / DedicatedWorkerGlobalScope native state.
pub struct WorkerGlobalScopeState {
    outside: loader::fetch::FetchClientSettings,
    settings: std::cell::OnceCell<loader::fetch::FetchClientSettings>,
    url: RefCell<Url>,
    name: String,
    user_agent: String,
    navigator_platform: String,
    hardware_concurrency: u32,
    referrer: String,
    secure_context: bool,
    script_type: WorkerScriptType,
    credentials: WorkerCredentials,
    time_origin: Instant,
    time_origin_epoch_ms: f64,
    proxy: DedicatedWorkerObjectProxy,
    transport: RefCell<Option<Box<dyn XMLHttpRequestTransport>>>,
    closing: Cell<bool>,
    timers: RefCell<WorkerTimers>,
    fetches: RefCell<Vec<PendingFetch>>,
    callbacks: RefCell<HashMap<String, JavaScriptFunction>>,
    /// The worker's PublicURLManager: the shared store and the URLs this
    /// global scope registered (revoked at ContextDestroyed).
    blob_urls: Option<WorkerBlobURLStore>,
    registered_blob_urls: RefCell<HashSet<String>>,
    /// The worker's MessagePorts by id (their JS objects hold the ids),
    /// the next id, the last port a message task was taken from (the
    /// round-robin cursor) and the worker loop's wake for their pipes.
    ports: RefCell<BTreeMap<u64, WorkerPort>>,
    next_port_id: Cell<u64>,
    port_cursor: Cell<u64>,
    port_wake: PortWake,
    /// The TextDecoders' codecs by id (text_decoder.cc's `codec_`).
    decoders: RefCell<foundation::IdMap<u64, TextDecoderOwner>>,
    next_decoder_id: Cell<u64>,
    /// The worker's BroadcastChannel connections by id (their JS objects
    /// hold the ids), the next id and the round-robin cursor of their
    /// message tasks; each connection wakes the worker loop.
    broadcast_channels: RefCell<BTreeMap<u64, BroadcastConnection>>,
    next_broadcast_id: Cell<u64>,
    broadcast_cursor: Cell<u64>,
    /// The CompressionStream / DecompressionStream transformers by id
    /// (modules/compression deflate_transformer.cc / inflate_transformer.cc).
    #[cfg(rechrom_stream_pipes)]
    compression: Option<WorkerCompression>,
    /// The worker's WebSockets and EventSources and their networking task
    /// source (`worker_network`).
    network: WorkerNetworkChannels,
    crypto: Option<Arc<dyn CryptoProvider>>,
    /// Pending requests in start order. Each completion wakes the worker loop.
    crypto_operations: RefCell<Vec<PendingCryptoOperation>>,
    /// The thread's EnqueueOrders, the tasks the global scope posts to its
    /// own task runners and its web scheduling queues (`worker_task_queue`).
    tasks: WorkerTaskQueue,
    /// The worker's LockManager client (`worker_platform`).
    locks: WorkerLockClient,
    /// The worker's URLPatterns (`worker_url_pattern`).
    url_patterns: Option<WorkerURLPatterns>,
    /// The worker's canvas objects (`worker_canvas`).
    canvas: WorkerCanvases,
}

impl WorkerGlobalScopeState {
    fn CompressionNatives(&self) -> &'static [&'static str] {
        #[cfg(rechrom_stream_pipes)]
        if self.compression.is_some() {
            return WorkerCompression::NATIVES;
        }
        &[]
    }

    /// The worker thread's task queues.
    pub fn Tasks(&self) -> &WorkerTaskQueue {
        &self.tasks
    }
    /// The worker's LockManager client.
    pub fn Locks(&self) -> &WorkerLockClient {
        &self.locks
    }
    /// The worker's canvas objects.
    pub fn Canvas(&self) -> &WorkerCanvases {
        &self.canvas
    }
    /// Performance::MonotonicTimeToDOMHighResTimeStamp on the global
    /// scope's time origin (an animation frame's timestamp).
    pub fn MonotonicTimeToDOMHighResTimeStamp(&self, time: Instant) -> f64 {
        time.saturating_duration_since(self.time_origin).as_secs_f64() * 1000.0
    }
    /// The worker loop's wake, callable from any thread.
    pub fn PortWake(&self) -> PortWake {
        self.port_wake.clone()
    }
    /// The global scope's secure context state (isSecureContext).
    pub fn IsSecureContext(&self) -> bool {
        self.secure_context
    }
    /// The worker's network channels.
    pub fn Network(&self) -> &WorkerNetworkChannels {
        &self.network
    }
    /// The worker's networking task source and network context (its
    /// transport) as the channels use them.
    pub fn NetworkHost(&self) -> WorkerChannelHost<'_> {
        WorkerChannelHost {
            channels: &self.network,
            transport: &self.transport,
        }
    }
    /// The global scope's facts its channels read: its URL (the base URL
    /// and the origin; a dedicated worker's origin is its URL's) and its
    /// secure context state.
    fn NetworkContext(&self) -> ChannelContext {
        let mut context = ChannelContext::ForURL(self.Url());
        context.settings = Some(self.Settings().clone());
        context.secure = self.secure_context;
        context
    }
    pub fn new(
        params: WorkerGlobalScopeParams,
        proxy: DedicatedWorkerObjectProxy,
        transport: Option<Box<dyn XMLHttpRequestTransport>>,
    ) -> Rc<Self> {
        let time_origin_epoch_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |elapsed| elapsed.as_secs_f64() * 1000.0);
        let port_wake = proxy.PortWake();
        let network = WorkerNetworkChannels::new(port_wake.clone());
        Rc::new(Self {
            outside: params.settings,
            settings: Default::default(),
            url: RefCell::new(params.url),
            name: params.name,
            user_agent: params.user_agent,
            navigator_platform: params.navigator_platform,
            hardware_concurrency: params.hardware_concurrency,
            referrer: params.referrer,
            secure_context: params.secure_context,
            script_type: params.script_type,
            credentials: params.credentials,
            time_origin: Instant::now(),
            time_origin_epoch_ms,
            proxy,
            transport: RefCell::new(transport),
            closing: Cell::new(false),
            timers: RefCell::new(WorkerTimers::default()),
            fetches: RefCell::new(Vec::new()),
            callbacks: RefCell::new(HashMap::new()),
            blob_urls: params.blob_urls,
            registered_blob_urls: RefCell::new(HashSet::new()),
            ports: RefCell::new(BTreeMap::new()),
            next_port_id: Cell::new(0),
            port_cursor: Cell::new(0),
            port_wake,
            decoders: RefCell::new(foundation::IdMap::new()),
            next_decoder_id: Cell::new(0),
            broadcast_channels: RefCell::new(BTreeMap::new()),
            next_broadcast_id: Cell::new(0),
            broadcast_cursor: Cell::new(0),
            #[cfg(rechrom_stream_pipes)]
            compression: params.stream_pipes.then(|| WorkerCompression {
                codecs: RefCell::default(),
                next_id: Cell::new(0),
                gzip_os_code: params.gzip_os_code,
            }),
            network,
            crypto: params.crypto,
            crypto_operations: RefCell::new(Vec::new()),
            tasks: WorkerTaskQueue::default(),
            locks: WorkerLockClient::default(),
            url_patterns: (crate::url_pattern::AVAILABLE && params.url_pattern)
                .then(WorkerURLPatterns::default),
            canvas: WorkerCanvases::new(params.images, params.canvas_modules, params.canvas_encoder),
        })
    }
    /// The first SubtleCrypto operation whose result arrived, removed from
    /// the in-flight list (its settlement is one worker task).
    pub fn TakeCompletedCryptoOperation(&self) -> Option<PendingCryptoOperation> {
        let mut operations = self.crypto_operations.borrow_mut();
        let index = operations.iter().position(PendingCryptoOperation::IsReady)?;
        Some(operations.remove(index))
    }
    /// WorkerGlobalScope::GetScriptType.
    pub fn ScriptType(&self) -> WorkerScriptType {
        self.script_type
    }
    fn Settings(&self) -> &loader::fetch::FetchClientSettings {
        self.settings.get().unwrap_or(&self.outside)
    }

    /// DedicatedWorkerGlobalScope::Initialize (cc:241-273,507-522). The
    /// root response installs policy before imports or script evaluation.
    pub fn Initialize(&self, url: Url, headers: &[(String, String)]) {
        if self.settings.get().is_some() {
            return;
        }
        let settings = match url.scheme() {
            "http" | "https" => self.outside.ForWorkerResponse(url.as_str(), headers),
            _ => self.outside.clone(),
        };
        *self.url.borrow_mut() = url;
        let _ = self.settings.set(settings);
    }

    /// Script loaders share Fetch admission and redirects. The classic
    /// importScripts loader consumes the internal (unfiltered) script bytes.
    pub fn ScriptRequest(
        &self,
        url: &str,
        mode: loader::network::FetchMode,
        worker_graph: bool,
    ) -> XMLHttpRequestData {
        use loader::network::{FetchCredentialsMode, FetchMode, FetchRedirectMode};
        use weborigin::content_security_policy::CSPRequestContext;
        // DedicatedWorkerGlobalScope::FetchAndRunModuleScript, cc:384-399.
        // Static descendants retain the constructor's fetcher and destination.
        let settings = if worker_graph { &self.outside } else { self.Settings() };
        let main = self.settings.get().is_none();
        let credentials = if mode == FetchMode::Cors {
            self.credentials
        } else {
            FetchCredentialsMode::SameOrigin
        };
        XMLHttpRequestData {
            method: "GET".into(),
            url: url.into(),
            referrer: if main { self.referrer.clone() } else { self.Url().into() },
            referrer_policy: Some(settings.referrer_policy),
            fetch: Some(settings.Request(
                if worker_graph {
                    CSPRequestContext::WorkerMainScript
                } else {
                    CSPRequestContext::WorkerScript
                },
                if main { FetchMode::SameOrigin } else { mode },
                credentials,
                FetchRedirectMode::Follow,
                false,
            )),
            ..Default::default()
        }
    }
    /// The worker's Blob URL store.
    pub fn BlobURLs(&self) -> Option<&WorkerBlobURLStore> {
        self.blob_urls.as_ref()
    }
    /// The worker's fetch context's start of `request` (WorkerFetchContext
    /// over its URLLoaderFactory; data: and blob: URLs resolve here, as the
    /// network service's data URL loader and the BlobURLStore's loader do).
    /// Only GET reads blob: URLs; the data: URL loader serves every method
    /// (net::DataURL::BuildResponse empties a HEAD body).
    pub fn StartLoad(&self, request: XMLHttpRequestData) -> WorkerLoad {
        let Ok(url) = Url::parse(&request.url) else {
            return WorkerLoad::Complete(Err(()));
        };
        if matches!(url.scheme(), "blob" | "data")
            && request.fetch.as_ref().is_some_and(|fetch| !fetch.AllowsCSP(&request.url, &request.url, false))
        {
            return WorkerLoad::Complete(Err(()));
        }
        let get = request.method.eq_ignore_ascii_case("GET");
        match url.scheme() {
            // DataURLLoaderFactory::CreateLoaderAndStart (content/browser/
            // data_url_loader_factory.cc:55-112).
            "data" => WorkerLoad::Complete(
                loader::fetch::xhr_transport::DataURLXMLHttpResponse(&XMLHttpRequestData {
                    url: url.as_str().to_owned(),
                    ..request
                })
                .map_err(|_| ()),
            ),
            "blob" if get => WorkerLoad::Complete(
                self.blob_urls
                    .as_ref()
                    .and_then(|store| store.Read(url.as_str()))
                    .map(|blob| XMLHttpResponseData {
                        expected_content_length: Some(blob.bytes.len() as u64),
                        headers: vec![
                            ("content-type".to_owned(), blob.content_type.clone()),
                            ("content-length".to_owned(), blob.bytes.len().to_string()),
                        ],
                        status: 200,
                        status_text: "OK".to_owned(),
                        final_url: url.as_str().to_owned(),
                        url_list: Vec::new(),
                        mime_type: blob.content_type.clone(),
                        body: blob.bytes.to_vec(),
                        ..Default::default()
                    })
                    .ok_or(()),
            ),
            "http" | "https" => {
                let started = self.WithTransport(|transport| {
                    transport.map(|transport| transport.Start(&request))
                });
                match started {
                    Some(Ok(operation)) => WorkerLoad::Pending(operation),
                    _ => WorkerLoad::Complete(Err(())),
                }
            }
            _ => WorkerLoad::Complete(Err(())),
        }
    }
    /// A load the worker blocks on (kRequestSynchronously): importScripts,
    /// a synchronous XMLHttpRequest. Termination abandons it.
    pub fn LoadSynchronously(&self, request: XMLHttpRequestData) -> Result<XMLHttpResponseData, ()> {
        match self.StartLoad(request) {
            WorkerLoad::Complete(result) => result,
            WorkerLoad::Pending(mut operation) => loop {
                if self.proxy.IsRequestedToTerminate() {
                    return Err(());
                }
                match operation.Poll() {
                    Ok(Some(response)) => return Ok(response),
                    Ok(None) => std::thread::sleep(SYNCHRONOUS_POLL),
                    Err(_) => return Err(()),
                }
            },
        }
    }
    /// A MessagePort pipe end entangled with a new port of this worker
    /// (MessagePort::Entangle): its pipe wakes the worker loop. Returns the
    /// port's id.
    pub fn EntanglePort(&self, end: CrossThreadPortEnd) -> u64 {
        let id = self.next_port_id.get() + 1;
        self.next_port_id.set(id);
        end.SetWake(Some(self.port_wake.clone()));
        self.ports
            .borrow_mut()
            .insert(id, WorkerPort { end, started: false });
        id
    }
    /// The next message of a started port, round-robin over the ports
    /// (each port's connector posts its own tasks).
    pub fn TakePortMessage(&self) -> Option<(u64, CrossThreadPortMessage)> {
        let ports = self.ports.borrow();
        let cursor = self.port_cursor.get();
        let next = ports
            .range(cursor + 1..)
            .chain(ports.range(..=cursor))
            .find(|(_, port)| port.started && port.end.HasMessage())
            .map(|(&id, _)| id)?;
        let message = ports.get(&next)?.end.TakeMessage()?;
        self.port_cursor.set(next);
        Some((next, message))
    }
    /// Whether one of the worker's BroadcastChannels has a message.
    pub fn HasBroadcastMessage(&self) -> bool {
        self.broadcast_channels
            .borrow()
            .values()
            .any(|channel| channel.Inbox().HasMessage())
    }
    /// Whether a started port has a message to dispatch.
    pub fn HasPortMessage(&self) -> bool {
        self.ports
            .borrow()
            .values()
            .any(|port| port.started && port.end.HasMessage())
    }
    /// Whether the worker still has an entangled, started port (pending
    /// activity the loop may wait on).
    pub fn HasStartedPorts(&self) -> bool {
        self.ports
            .borrow()
            .values()
            .any(|port| port.started && !port.end.IsClosed() && !port.end.IsPeerClosed())
    }
    /// The next message delivered to one of the worker's BroadcastChannels,
    /// round-robin over the channels (BroadcastChannel::OnMessage).
    pub fn TakeBroadcastMessage(&self) -> Option<(u64, Arc<[u8]>)> {
        let channels = self.broadcast_channels.borrow();
        let cursor = self.broadcast_cursor.get();
        let next = channels
            .range(cursor + 1..)
            .chain(channels.range(..=cursor))
            .find(|(_, channel)| channel.Inbox().HasMessage())
            .map(|(&id, _)| id)?;
        let message = channels.get(&next)?.Inbox().TakeMessage()?;
        self.broadcast_cursor.set(next);
        Some((next, message))
    }
    /// The ports `ids` give up their pipe ends to travel with a message
    /// (MessagePort::DisentanglePorts). A missing id was neutered or closed.
    fn DisentanglePorts(&self, ids: &[u64]) -> Result<Vec<CrossThreadPortEnd>, HostResult> {
        let mut ports = self.ports.borrow_mut();
        for (index, id) in ids.iter().enumerate() {
            if !ports.contains_key(id) {
                return Err(DOMFailure(
                    "DataCloneError",
                    format!("Port at index {index} is already neutered."),
                ));
            }
        }
        Ok(ids
            .iter()
            .filter_map(|id| ports.remove(id))
            .map(|port| {
                port.end.SetWake(None);
                port.end
            })
            .collect())
    }
    /// MessagePort::EntanglePorts (message_port.cc:313-335). The receiving
    /// context creates one wrapper per channel before deserialization.
    pub(super) fn WrapMessagePorts(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        ids: impl IntoIterator<Item = u64>,
    ) -> Result<Vec<HostValue>, HostResult> {
        ids.into_iter().map(|id| {
            let Some(create) = self.Callback("createport") else {
                return Err(DOMFailure("DataCloneError", "MessagePort is unavailable.".into()));
            };
            let result = runtime.CallValue(
                &HostValue::JavaScriptFunction(create),
                &HostValue::default(),
                &[HostValue::Number(id as f64)],
            );
            if Failed(&result) { Err(result) } else { Ok(result.value) }
        }).collect()
    }
    /// WorkerGlobalScope::Url.
    pub fn Url(&self) -> Url {
        self.url.borrow().clone()
    }
    pub fn Proxy(&self) -> &DedicatedWorkerObjectProxy {
        &self.proxy
    }
    /// The worker's transport, lent for one synchronous load.
    pub fn WithTransport<R>(
        &self,
        run: impl FnOnce(Option<&mut Box<dyn XMLHttpRequestTransport>>) -> R,
    ) -> R {
        let mut transport = self.transport.borrow_mut();
        run(transport.as_mut())
    }
    /// WorkerGlobalScope::close was called (`closing_`).
    pub fn IsClosing(&self) -> bool {
        self.closing.get()
    }
    /// The bootstrap's entry point `name` (`__workerRegister`).
    pub fn Callback(&self, name: &str) -> Option<JavaScriptFunction> {
        self.callbacks.borrow().get(name).cloned()
    }
    pub fn Timers(&self) -> &RefCell<WorkerTimers> {
        &self.timers
    }
    pub fn HasPendingFetches(&self) -> bool {
        !self.fetches.borrow().is_empty()
    }
    /// The fetches whose load finished, removed from the in-flight list.
    pub fn TakeCompletedFetches(&self) -> Vec<FetchCompletion> {
        let mut completed = Vec::new();
        let mut fetches = self.fetches.borrow_mut();
        let mut index = 0;
        while index < fetches.len() {
            let response = match fetches[index].operation.Poll() {
                Ok(Some(response)) => Ok(response),
                Ok(None) => {
                    index += 1;
                    continue;
                }
                Err(_) => Err(()),
            };
            let fetch = fetches.remove(index);
            completed.push(FetchCompletion {
                resolve: fetch.resolve,
                reject: fetch.reject,
                url: fetch.url,
                response,
            });
        }
        completed
    }
    /// The global scope's teardown (WorkerGlobalScope::Dispose): its
    /// timers, fetches and the bootstrap's callbacks release their script
    /// values before the realm.
    pub fn Dispose(&self) {
        self.timers.borrow_mut().Clear();
        let fetches = std::mem::take(&mut *self.fetches.borrow_mut());
        drop(fetches);
        let crypto_operations = std::mem::take(&mut *self.crypto_operations.borrow_mut());
        drop(crypto_operations);
        let callbacks = std::mem::take(&mut *self.callbacks.borrow_mut());
        drop(callbacks);
        // DOMScheduler::ContextDestroyed drops the posted tasks; the Web
        // Locks client leaves the table (LockManager::ContextDestroyed).
        self.tasks.Clear();
        self.locks.Dispose();
        // The WebSockets' and EventSources' ContextDestroyed, while the
        // transport still lives.
        self.network.Dispose(&self.NetworkHost());
        let transport = self.transport.borrow_mut().take();
        drop(transport);
        // MessagePort::ContextDestroyed closes every port's pipe;
        // PublicURLManager::ContextDestroyed revokes the scope's URLs.
        let ports = std::mem::take(&mut *self.ports.borrow_mut());
        drop(ports);
        self.decoders.borrow_mut().clear();
        if let Some(patterns) = &self.url_patterns {
            patterns.Clear();
        }
        self.canvas.Clear();
        // BroadcastChannel::ContextDestroyed disconnects every channel.
        let channels = std::mem::take(&mut *self.broadcast_channels.borrow_mut());
        drop(channels);
        #[cfg(rechrom_stream_pipes)]
        if let Some(compression) = &self.compression {
            compression.codecs.borrow_mut().clear();
        }
        if let Some(store) = &self.blob_urls {
            for url in self.registered_blob_urls.borrow_mut().drain() {
                store.Revoke(&url);
            }
        }
    }
}

impl FetchCompletion {
    /// Settle the promise: a Response record ([status, statusText, url,
    /// header name / value list, body]) or a TypeError ("Failed to fetch").
    pub fn Settle(self, runtime: &mut dyn JavaScriptHostRuntime) {
        match self.response {
            Ok(response) => {
                let record = ResponseRecord(response, self.url);
                Settle(runtime, &self.resolve, record);
            }
            Err(()) => {
                let error = runtime.NewError(JavaScriptExceptionKind::kTypeError, "Failed to fetch");
                Settle(runtime, &self.reject, error);
            }
        }
    }
}

/// The response record the bootstrap's Response / XMLHttpRequest read:
/// [status, statusText, url, header pairs, body, type, redirected, null body,
/// expected content length (zero if unknown)].
fn ResponseRecord(mut response: XMLHttpResponseData, requested_url: String) -> HostValue {
    let body = response.TakeFetchBody();
    let null_body = body.is_none();
    let mut headers = Vec::with_capacity(response.headers.len() * 2 + 2);
    let mut has_content_type = false;
    for (name, value) in response.headers {
        has_content_type |= name.eq_ignore_ascii_case("content-type");
        headers.push(HostValue::String(name));
        headers.push(HostValue::String(value));
    }
    if !has_content_type && !response.mime_type.is_empty() {
        headers.push(HostValue::String("content-type".into()));
        headers.push(HostValue::String(response.mime_type));
    }
    use loader::fetch::xhr_transport::FetchResponseType;
    let kind = crate::global_fetch::ResponseKind(response.response_type).AsStr();
    let url =
        if response.final_url.is_empty() && response.response_type != FetchResponseType::Opaque {
            requested_url
        } else {
            response.final_url
        };
    HostValue::Array(vec![
        HostValue::Number(response.status as f64),
        HostValue::String(response.status_text),
        HostValue::String(url),
        HostValue::Array(headers),
        HostValue::Bytes(Arc::from(body.unwrap_or_default())),
        HostValue::String(kind.into()),
        HostValue::Boolean(response.url_list.len() > 1),
        HostValue::Boolean(null_body),
        HostValue::Number(response.expected_content_length.unwrap_or(0) as f64),
    ])
}

fn Settle(runtime: &mut dyn JavaScriptHostRuntime, function: &JavaScriptFunction, value: HostValue) {
    let result = runtime.CallValue(
        &HostValue::JavaScriptFunction(function.clone()),
        &HostValue::default(),
        &[value],
    );
    if let Some(thrown) = result.thrown {
        runtime.ReportException(&thrown);
    }
}

fn Value(value: HostValue) -> HostResult {
    HostResult {
        value,
        ..Default::default()
    }
}

/// A DOMException the bootstrap throws: `[name, message]`.
fn DOMFailure(name: &str, message: String) -> HostResult {
    Value(HostValue::Array(vec![
        HostValue::String(name.into()),
        HostValue::String(message),
    ]))
}

fn Failed(result: &HostResult) -> bool {
    result.thrown.is_some() || result.exception.is_some()
}

/// IDL DOMString conversion of an argument the bootstrap already converted.
fn Text(runtime: &mut dyn JavaScriptHostRuntime, value: &HostValue) -> Result<String, HostResult> {
    match value {
        HostValue::String(text) => return Ok(text.clone()),
        HostValue::String16(units) => return Ok(String::from_utf16_lossy(units)),
        _ => {}
    }
    let converted = runtime.ToString(value);
    if Failed(&converted) {
        return Err(converted);
    }
    Ok(match &converted.value {
        HostValue::String(text) => text.clone(),
        HostValue::String16(units) => String::from_utf16_lossy(units),
        other => runtime
            .PrimitiveString(other)
            .map(|units| String::from_utf16_lossy(&units))
            .unwrap_or_default(),
    })
}

fn Number(runtime: &mut dyn JavaScriptHostRuntime, value: &HostValue) -> f64 {
    match value {
        HostValue::Number(number) => *number,
        HostValue::Boolean(flag) => f64::from(u8::from(*flag)),
        _ => {
            let converted = runtime.ToNumber(value);
            match converted.value {
                HostValue::Number(number) if !Failed(&converted) => number,
                _ => f64::NAN,
            }
        }
    }
}

/// An IDL exception of a shared native implementation, thrown as is.
fn IDLFailure(error: IDLException) -> HostResult {
    match error.Data() {
        Some(IDLExceptionData::RangeError(message)) => {
            HostResult::Failure(JavaScriptExceptionKind::kRangeError, message)
        }
        Some(IDLExceptionData::TypeError(message)) => {
            HostResult::Failure(JavaScriptExceptionKind::kTypeError, message)
        }
        _ => HostResult::Failure(JavaScriptExceptionKind::kTypeError, "The operation failed."),
    }
}

/// The bootstrap's request arguments (URL, method, body, fetch options, then header name /
/// value pairs) with the URL resolved against the global scope's URL.
/// `Ok(Err(()))` for an invalid URL; `Err` for a conversion exception.
fn RequestArguments(
    state: &WorkerGlobalScopeState,
    runtime: &mut dyn JavaScriptHostRuntime,
    args: &[HostValue],
) -> Result<Result<XMLHttpRequestData, ()>, HostResult> {
    let url = Text(runtime, &args.first().cloned().unwrap_or_default())?;
    let method = Text(runtime, &args.get(1).cloned().unwrap_or_default())?;
    let body = match args.get(2) {
        Some(HostValue::Bytes(bytes)) => bytes.to_vec(),
        Some(HostValue::String(text)) => text.clone().into_bytes(),
        _ => Vec::new(),
    };
    use crate::headers::FetchHeaderList;
    use loader::network::{
        cors, FetchCredentialsMode, FetchMode, FetchRedirectMode, ReferrerPolicy,
    };
    use weborigin::content_security_policy::CSPRequestContext;
    let method = cors::NormalizeMethod(&method);
    if cors::IsForbiddenMethod(&method) || !FetchHeaderList::IsValidHeaderName(&method) {
        return Ok(Err(()));
    }
    let option = |index: usize| match args.get(index) {
        Some(HostValue::String(s)) => s.as_str(),
        _ => "",
    };
    let (context, mode) = match option(3) {
        "xhr" => (CSPRequestContext::XMLHttpRequest, FetchMode::Cors),
        "cors" => (CSPRequestContext::Fetch, FetchMode::Cors),
        "same-origin" => (CSPRequestContext::Fetch, FetchMode::SameOrigin),
        "no-cors" if cors::IsCorsSafelistedMethod(&method) => {
            (CSPRequestContext::Fetch, FetchMode::NoCors)
        }
        _ => return Ok(Err(())),
    };
    let credentials = match option(4) {
        "omit" => FetchCredentialsMode::Omit,
        "include" => FetchCredentialsMode::Include,
        "same-origin" => FetchCredentialsMode::SameOrigin,
        _ => return Ok(Err(())),
    };
    let redirect = match option(5) {
        "follow" => FetchRedirectMode::Follow,
        "manual" => FetchRedirectMode::Manual,
        "error" => FetchRedirectMode::Error,
        _ => return Ok(Err(())),
    };
    let referrer_policy =
        ReferrerPolicy::FromString(option(6)).unwrap_or(state.Settings().referrer_policy);
    let headers = crate::headers::Headers::ForRequest(mode == FetchMode::NoCors);
    for pair in args.get(8..).unwrap_or(&[]).chunks_exact(2) {
        let name = Text(runtime, &pair[0])?;
        let value = Text(runtime, &pair[1])?;
        headers.Append(&name, &value).map_err(IDLFailure)?;
    }
    let headers = headers.header_list.borrow().SortAndCombine();
    let Ok(url) = state.Url().join(&url) else {
        return Ok(Err(()));
    };
    let mut fetch = state.Settings().Request(context, mode, credentials, redirect, false);
    fetch.preflight_cache_mode = cors::PreflightCacheMode::FromRequestCache(option(7));
    Ok(Ok(XMLHttpRequestData {
        method,
        url: url.as_str().to_owned(),
        referrer: state.Url().to_string(),
        referrer_policy: Some(referrer_policy),
        fetch: Some(fetch),
        body,
        headers,
        ..Default::default()
    }))
}

/// The transfer arguments `[port count, port ids..., buffers...]` the
/// bootstrap passes after a message: the MessagePort ids and the
/// ArrayBuffers (PostMessageHelper's split of the transfer list).
fn TransferArguments(
    runtime: &mut dyn JavaScriptHostRuntime,
    args: &[HostValue],
) -> (Vec<u64>, Vec<HostValue>) {
    let count = args.first().map_or(0.0, |value| Number(runtime, value));
    let count = if count.is_finite() && count > 0.0 {
        (count as usize).min(args.len().saturating_sub(1))
    } else {
        0
    };
    let mut ids = Vec::with_capacity(count);
    for value in args.get(1..1 + count).unwrap_or(&[]) {
        let id = Number(runtime, value);
        ids.push(if id.is_finite() { id as u64 } else { 0 });
    }
    let buffers = args.get(1 + count..).map(<[HostValue]>::to_vec).unwrap_or_default();
    (ids, buffers)
}

/// A serialization failure: a DataCloneError for the bootstrap to throw,
/// or the author exception rethrown as is.
fn SerializationFailure(error: javascript::JavaScriptSerializationError) -> HostResult {
    match error {
        javascript::JavaScriptSerializationError::DataCloneError(message) => {
            DOMFailure("DataCloneError", message)
        }
        javascript::JavaScriptSerializationError::Exception { value, exception } => HostResult {
            thrown: Some(value),
            exception: Some(exception),
            ..Default::default()
        },
    }
}

/// The URL record's components in the bootstrap's order (DOMURLUtils
/// getters: href, origin, protocol, username, password, host, hostname,
/// port, pathname, search, hash).
fn URLParts(url: &Url) -> HostValue {
    HostValue::Array(
        [
            quirks::href(url).to_owned(),
            quirks::origin(url),
            quirks::protocol(url).to_owned(),
            quirks::username(url).to_owned(),
            quirks::password(url).to_owned(),
            quirks::host(url).to_owned(),
            quirks::hostname(url).to_owned(),
            quirks::port(url).to_owned(),
            quirks::pathname(url).to_owned(),
            quirks::search(url).to_owned(),
            quirks::hash(url).to_owned(),
        ]
        .into_iter()
        .map(HostValue::String)
        .collect(),
    )
}

/// One native member call, outside the host's borrow.
fn InvokeNative(
    state: &Rc<WorkerGlobalScopeState>,
    member: &str,
    args: &[HostValue],
    runtime: &mut dyn JavaScriptHostRuntime,
) -> HostResult {
    let argument = |index: usize| args.get(index).cloned().unwrap_or_default();
    match member {
        // WebSocket and EventSource members (`worker_network`): the
        // operation name, then its arguments.
        // The scheduler, Web Locks, Permissions and StorageManager members
        // (`worker_platform`): the operation name, then its arguments.
        "__workerPlatform" => crate::workers::worker_platform::Invoke(state, args, runtime),
        // OffscreenCanvas, its contexts, ImageBitmap and Path2D, and the
        // worker's requestAnimationFrame (`worker_canvas`).
        "__workerCanvas" => {
            let proxy = state.proxy.clone();
            state.canvas.Invoke(args, &move || proxy.RequestBeginFrame())
        }
        "__workerNetwork" => {
            let host = state.NetworkHost();
            let context = state.NetworkContext();
            state.network.Invoke(&host, &context, args)
        }
        // URLPattern members (`worker_url_pattern`): the operation name,
        // then its arguments; the expressions run on the realm's RegExp.
        "__workerURLPattern" if crate::url_pattern::AVAILABLE => {
            let Some(patterns) = state.url_patterns.as_ref() else {
                return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
            };
            patterns.Invoke(state.Callback("urlpatternregexp"), runtime, args)
        }
        // Provider completion wakes the worker loop, which settles the
        // promise in a task (`TakeCompletedCryptoOperation`).
        "__workerWebCrypto" => {
            let Some(provider) = state.crypto.as_deref() else {
                return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
            };
            match webapi_bindings::web_crypto::StartCryptoOperation(provider, args, Some(state.port_wake.clone())) {
                Ok(operation) => {
                    state.crypto_operations.borrow_mut().push(operation);
                    HostResult::default()
                }
                Err(failure) => failure,
            }
        }
        // DedicatedWorkerGlobalScope::postMessage (dedicated_worker_global_
        // scope.cc:413-465): serialize with the transfer list's
        // ArrayBuffers (PostMessageHelper::SerializeMessageByMove), then
        // DedicatedWorkerObjectProxy::PostMessageToWorkerObject.
        // The bootstrap passes (message, port count, port ids..., buffers...);
        // the transferred ports give up their pipe ends
        // (MessagePort::DisentanglePorts), which travel with the message.
        "__workerPostMessage" => {
            let (port_ids, buffers) = TransferArguments(runtime, args.get(1..).unwrap_or(&[]));
            let serialized = match runtime.SerializeWithTransfer(&argument(0), &buffers) {
                Ok(serialized) => serialized,
                Err(error) => return SerializationFailure(error),
            };
            let ports = match state.DisentanglePorts(&port_ids) {
                Ok(ports) => ports,
                Err(failure) => return failure,
            };
            state.proxy.PostMessageToWorkerObject(TransferableMessage {
                message: serialized.StorageBytes(),
                ports,
            });
            HostResult::default()
        }
        // MessageChannel::MessageChannel (message_channel.cc:33-43) on the
        // worker: one pipe, two ports of this global scope.
        "__workerChannelCreate" => {
            let (first, second) = CrossThreadPortEnd::Pair();
            let first = state.EntanglePort(first);
            let second = state.EntanglePort(second);
            Value(HostValue::Array(vec![
                HostValue::Number(first as f64),
                HostValue::Number(second as f64),
            ]))
        }
        // MessagePort::postMessage (message_port.cc:102-168): (port id,
        // message, port count, port ids..., buffers...). The source port in
        // its own transfer list is a DataCloneError; a closed or neutered
        // source drops the message.
        "__workerPortPostMessage" => {
            let source = Number(runtime, &argument(0));
            let (port_ids, buffers) = TransferArguments(runtime, args.get(2..).unwrap_or(&[]));
            let source = if source.is_finite() { source as u64 } else { 0 };
            if let Some(index) = port_ids.iter().position(|&id| id == source) {
                return DOMFailure(
                    "DataCloneError",
                    format!("Port at index {index} contains the source port."),
                );
            }
            let serialized = match runtime.SerializeWithTransfer(&argument(1), &buffers) {
                Ok(serialized) => serialized,
                Err(error) => return SerializationFailure(error),
            };
            let ports = match state.DisentanglePorts(&port_ids) {
                Ok(ports) => ports,
                Err(failure) => return failure,
            };
            if let Some(port) = state.ports.borrow().get(&source) {
                port.end.PostMessage(CrossThreadPortMessage {
                    message: serialized.StorageBytes(),
                    ports,
                });
            }
            HostResult::default()
        }
        // MessagePort::start (message_port.cc:184-195).
        "__workerPortStart" => {
            let id = Number(runtime, &argument(0));
            if id.is_finite() {
                if let Some(port) = state.ports.borrow_mut().get_mut(&(id as u64)) {
                    port.started = true;
                }
            }
            HostResult::default()
        }
        // MessagePort::close (message_port.cc:197-208), also for a port
        // whose object was collected unstarted: the pipe end closes.
        "__workerPortClose" => {
            let id = Number(runtime, &argument(0));
            if id.is_finite() {
                let port = state.ports.borrow_mut().remove(&(id as u64));
                drop(port);
            }
            HostResult::default()
        }
        // URL.createObjectURL (url_file_api.cc -> PublicURLManager::
        // RegisterURL) of a Blob's bytes and type.
        "__workerBlobURLCreate" => {
            let bytes: Arc<[u8]> = match args.first() {
                Some(HostValue::Bytes(bytes)) => bytes.clone(),
                _ => Arc::from(Vec::new()),
            };
            let content_type = match Text(runtime, &argument(1)) {
                Ok(text) => text,
                Err(error) => return error,
            };
            let Some(store) = state.blob_urls.as_ref() else {
                return Value(HostValue::String(String::new()));
            };
            let origin = state.Url().origin().ascii_serialization();
            let url = store.Register(
                &origin,
                Arc::new(BlobData {
                    bytes,
                    content_type,
                }),
            );
            state.registered_blob_urls.borrow_mut().insert(url.clone());
            Value(HostValue::String(url))
        }
        // URL.revokeObjectURL (PublicURLManager::Revoke).
        "__workerBlobURLRevoke" => {
            let url = match Text(runtime, &argument(0)) {
                Ok(text) => text,
                Err(error) => return error,
            };
            if let Some(store) = state.blob_urls.as_ref() {
                if store.Revoke(&url) {
                    state.registered_blob_urls.borrow_mut().remove(&url);
                }
            }
            HostResult::default()
        }
        // TextDecoder::Create (text_decoder.cc:42-58) with the Window's
        // codec owner: [id, encoding name], or the RangeError.
        "__workerTextDecoderCreate" => {
            let label = match Text(runtime, &argument(0)) {
                Ok(text) => text,
                Err(error) => return error,
            };
            let fatal = matches!(args.get(1), Some(HostValue::Boolean(true)));
            let ignore_bom = matches!(args.get(2), Some(HostValue::Boolean(true)));
            match TextDecoderOwner::Create(&label, fatal, ignore_bom) {
                Ok(decoder) => {
                    let id = state.next_decoder_id.get() + 1;
                    state.next_decoder_id.set(id);
                    let name = decoder.EncodingName();
                    state.decoders.borrow_mut().insert(id, decoder);
                    Value(HostValue::Array(vec![
                        HostValue::Number(id as f64),
                        HostValue::String(name),
                    ]))
                }
                Err(error) => IDLFailure(error),
            }
        }
        // TextDecoder::decode (text_decoder.cc:78-141): (id, bytes, stream).
        "__workerTextDecoderDecode" => {
            let id = Number(runtime, &argument(0));
            let bytes: &[u8] = match args.get(1) {
                Some(HostValue::Bytes(bytes)) => bytes,
                _ => &[],
            };
            let stream = matches!(args.get(2), Some(HostValue::Boolean(true)));
            let decoders = state.decoders.borrow();
            let Some(decoder) = (id.is_finite()).then(|| decoders.get(&(id as u64))).flatten() else {
                return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
            };
            match decoder.Decode(bytes, stream) {
                Ok(text) => Value(HostValue::String(text)),
                Err(error) => IDLFailure(error),
            }
        }
        // The TextDecoder object was collected: its codec goes.
        "__workerTextDecoderRelease" => {
            let id = Number(runtime, &argument(0));
            if id.is_finite() {
                state.decoders.borrow_mut().remove(&(id as u64));
            }
            HostResult::default()
        }
        // BroadcastChannel::BroadcastChannel (broadcast_channel.cc): connect
        // to the process's provider under the worker's storage key (its
        // origin; an opaque origin's channels reach no other context).
        // Returns the connection's id.
        "__workerBroadcastChannelCreate" => {
            let name = match Text(runtime, &argument(0)) {
                Ok(text) => text,
                Err(error) => return error,
            };
            let key = BroadcastKey(&state.Url().origin(), Rc::as_ptr(state) as usize);
            let wake = state.port_wake.clone();
            let connection = BroadcastConnection::Connect(key, name, Some(wake));
            let id = state.next_broadcast_id.get() + 1;
            state.next_broadcast_id.set(id);
            state.broadcast_channels.borrow_mut().insert(id, connection);
            Value(HostValue::Number(id as f64))
        }
        // BroadcastChannel::postMessage (broadcast_channel.cc): (id,
        // message). A closing worker ignores the call; a disconnected
        // channel was checked by the bootstrap.
        "__workerBroadcastChannelPost" => {
            let id = Number(runtime, &argument(0));
            if state.IsClosing() {
                return HostResult::default();
            }
            let serialized = match runtime.SerializeWithTransfer(&argument(1), &[]) {
                Ok(serialized) => serialized,
                Err(error) => return SerializationFailure(error),
            };
            if id.is_finite() {
                if let Some(channel) = state.broadcast_channels.borrow().get(&(id as u64)) {
                    channel.Post(serialized.StorageBytes());
                }
            }
            HostResult::default()
        }
        // BroadcastChannel::close / CloseInternal, also for a channel whose
        // object was collected.
        "__workerBroadcastChannelClose" => {
            let id = Number(runtime, &argument(0));
            if id.is_finite() {
                let channel = state.broadcast_channels.borrow_mut().remove(&(id as u64));
                drop(channel);
            }
            HostResult::default()
        }
        #[cfg(rechrom_stream_pipes)]
        name if WorkerCompression::NATIVES.contains(&name) => {
            let Some(compression) = &state.compression else {
                return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
            };
            compression.Invoke(name, args, runtime)
        }
        // XMLHttpRequest::send of a synchronous request (xml_http_request.
        // cc:1097-1159, kRequestSynchronously): the worker blocks until the
        // response record, or null for a network error.
        "__workerFetchSync" => {
            let request = match RequestArguments(state, runtime, args) {
                Ok(Ok(request)) => request,
                Ok(Err(())) => return Value(HostValue::Null(JavaScriptNull)),
                Err(error) => return error,
            };
            let url = request.url.clone();
            match state.LoadSynchronously(request) {
                Ok(response) => Value(ResponseRecord(response, url)),
                Err(()) => Value(HostValue::Null(JavaScriptNull)),
            }
        }
        // WorkerGlobalScope::close (worker_global_scope.cc:274-278).
        "__workerClose" => {
            state.closing.set(true);
            HostResult::default()
        }
        // WorkerGlobalScope::ImportScriptsInternal (worker_global_scope.cc:
        // 319-428): parse every URL first, then fetch and run each in order;
        // a script's exception is rethrown.
        "__workerImportScripts" => {
            // worker_global_scope.cc ImportScriptsInternal: a module global
            // scope throws (WorkerGlobalScope.importScripts is classic only).
            if state.script_type == WorkerScriptType::Module {
                return HostResult::Failure(
                    JavaScriptExceptionKind::kTypeError,
                    "Module scripts don't support importScripts().",
                );
            }
            let base = state.Url();
            let mut urls = Vec::with_capacity(args.len());
            for value in args {
                let text = match Text(runtime, value) {
                    Ok(text) => text,
                    Err(error) => return error,
                };
                match base.join(&text) {
                    Ok(url) => urls.push(url),
                    Err(_) => {
                        return DOMFailure("SyntaxError", format!("The URL '{text}' is invalid."))
                    }
                }
            }
            for url in urls {
                let loaded = worker_script_loader::Load(state, &url, false);
                let script = match loaded {
                    Ok(script) => script,
                    Err(message) => return DOMFailure("NetworkError", message),
                };
                let source: Vec<u16> = script.source.encode_utf16().collect();
                let result = runtime.EvaluateClassicScript(&source, url.as_str());
                if Failed(&result) {
                    return result;
                }
            }
            HostResult::default()
        }
        // WindowOrWorkerGlobalScope setTimeout / setInterval (DOMTimer).
        "__workerSetTimer" => {
            let handler = match args.first() {
                Some(HostValue::JavaScriptFunction(function)) => {
                    TimerHandler::Function(function.clone())
                }
                Some(value) => match runtime.CallableFunction(value) {
                    Some(function) => TimerHandler::Function(function),
                    None => match Text(runtime, value) {
                        Ok(source) => TimerHandler::Source(source),
                        Err(error) => return error,
                    },
                },
                None => TimerHandler::Source(String::new()),
            };
            let timeout = args.get(1).map_or(0.0, |value| Number(runtime, value));
            let repeating = matches!(args.get(2), Some(HostValue::Boolean(true)));
            let arguments = args.get(3..).map(<[HostValue]>::to_vec).unwrap_or_default();
            let id = state
                .timers
                .borrow_mut()
                .Install(handler, arguments, timeout, repeating);
            Value(HostValue::Number(f64::from(id)))
        }
        // clearTimeout / clearInterval (DOMTimer::RemoveByID).
        "__workerClearTimer" => {
            let id = Number(runtime, &argument(0));
            if id.is_finite() {
                state.timers.borrow_mut().Remove(id as i32);
            }
            HostResult::default()
        }
        // UniversalGlobalScope::structuredClone (universal_global_scope.cc:
        // 70-110): serialize with the transfer list, then deserialize.
        "__workerStructuredClone" => {
            let (ids, buffers) = TransferArguments(runtime, args.get(1..).unwrap_or(&[]));
            let serialized = match runtime.SerializeWithTransfer(&argument(0), &buffers) {
                Ok(serialized) => serialized,
                Err(error) => return SerializationFailure(error),
            };
            let channels = match state.DisentanglePorts(&ids) {
                Ok(channels) => channels,
                Err(error) => return error,
            };
            let ids = channels.into_iter().map(|end| state.EntanglePort(end));
            let ports = match state.WrapMessagePorts(runtime, ids) {
                Ok(ports) => ports,
                Err(error) => return error,
            };
            match runtime.DeserializeWithMessagePorts(&serialized, &ports) {
                Ok(value) => Value(HostValue::Array(vec![value])),
                Err(error) => SerializationFailure(error),
            }
        }
        // GlobalFetch::ScopedFetcher::Fetch (global_fetch.cc:65-170) over
        // the worker's transport: the promise of the response record.
        "__workerFetch" => {
            let capability = match runtime.NewPromiseCapability() {
                Ok(capability) => capability,
                Err(exception) => {
                    return HostResult {
                        exception: Some(exception),
                        ..Default::default()
                    }
                }
            };
            let promise = capability.promise.clone();
            let reject = |runtime: &mut dyn JavaScriptHostRuntime| {
                let error = runtime.NewError(JavaScriptExceptionKind::kTypeError, "Failed to fetch");
                Settle(runtime, &capability.reject, error);
            };
            let request = match RequestArguments(state, runtime, args) {
                Ok(Ok(request)) => request,
                Ok(Err(())) => {
                    reject(&mut *runtime);
                    return Value(promise);
                }
                Err(error) => return error,
            };
            let url = request.url.clone();
            match state.StartLoad(request) {
                WorkerLoad::Complete(response) => FetchCompletion {
                    resolve: capability.resolve.clone(),
                    reject: capability.reject.clone(),
                    url,
                    response,
                }
                .Settle(runtime),
                WorkerLoad::Pending(operation) => state.fetches.borrow_mut().push(PendingFetch {
                    operation,
                    resolve: capability.resolve.clone(),
                    reject: capability.reject.clone(),
                    url,
                }),
            }
            Value(promise)
        }
        // The message and location of a thrown value (v8::Message), for the
        // ErrorEvent the bootstrap dispatches: [message, url, line, column].
        "__workerExceptionInfo" => {
            let message = runtime.ExceptionMessage(&argument(0));
            let (url, line, column) = message.location.map_or((String::new(), 0, 0), |location| {
                (location.source_name, location.line, location.column + 1)
            });
            Value(HostValue::Array(vec![
                HostValue::String16(message.message.into()),
                HostValue::String(url),
                HostValue::Number(line as f64),
                HostValue::Number(column as f64),
            ]))
        }
        // WorkerGlobalScope::ExceptionThrown -> DedicatedWorkerObjectProxy::
        // ReportException (worker_global_scope.cc:807-812) for an error the
        // global scope's ErrorEvent did not cancel.
        "__workerForwardError" => {
            let message = Text(runtime, &argument(0)).unwrap_or_default();
            let url = Text(runtime, &argument(1)).unwrap_or_default();
            let line = Number(runtime, &argument(2));
            let column = Number(runtime, &argument(3));
            state.proxy.ReportException(
                message,
                CrossThreadSourceLocation {
                    url,
                    line: if line.is_finite() { line.max(0.0) as u32 } else { 0 },
                    column: if column.is_finite() { column.max(0.0) as u32 } else { 0 },
                },
            );
            HostResult::default()
        }
        // The bootstrap's entry points the worker loop calls.
        "__workerRegister" => {
            let name = match Text(runtime, &argument(0)) {
                Ok(text) => text,
                Err(error) => return error,
            };
            let function = match args.get(1) {
                Some(HostValue::JavaScriptFunction(function)) => Some(function.clone()),
                Some(value) => runtime.CallableFunction(value),
                None => None,
            };
            if let Some(function) = function {
                state.callbacks.borrow_mut().insert(name, function);
            }
            HostResult::default()
        }
        // The global scope's fixed facts (name, origin, WorkerNavigator,
        // the time origin, isSecureContext).
        "__workerScopeInfo" => Value(HostValue::Record(vec![
            ("name".into(), HostValue::String(state.name.clone())),
            (
                "origin".into(),
                HostValue::String(state.Url().origin().ascii_serialization()),
            ),
            ("userAgent".into(), HostValue::String(state.user_agent.clone())),
            ("platform".into(), HostValue::String(state.navigator_platform.clone())),
            (
                "hardwareConcurrency".into(),
                HostValue::Number(f64::from(state.hardware_concurrency)),
            ),
            ("timeOrigin".into(), HostValue::Number(state.time_origin_epoch_ms)),
            ("secure".into(), HostValue::Boolean(state.secure_context)),
            (
                "module".into(),
                HostValue::Boolean(state.script_type == WorkerScriptType::Module),
            ),
        ])),
        // WorkerLocation's URL (WorkerGlobalScope::Url).
        "__workerLocationHref" => Value(HostValue::String(state.Url().as_str().to_owned())),
        // WorkerPerformance::now: milliseconds since the time origin.
        "__workerNow" => Value(HostValue::Number(
            state.time_origin.elapsed().as_secs_f64() * 1000.0,
        )),
        // KURL(base, input) for URL / WorkerLocation: the record's
        // components, or null when parsing fails.
        "__workerParseURL" => {
            let input = match Text(runtime, &argument(0)) {
                Ok(text) => text,
                Err(error) => return error,
            };
            let base = match args.get(1) {
                None | Some(HostValue::Undefined(_)) => None,
                Some(value) => match Text(runtime, value) {
                    Ok(text) => Some(text),
                    Err(error) => return error,
                },
            };
            let parsed = match base {
                Some(base) => Url::parse(&base)
                    .ok()
                    .and_then(|base| Url::options().base_url(Some(&base)).parse(&input).ok()),
                None => Url::parse(&input).ok(),
            };
            Value(parsed.map_or(HostValue::Null(JavaScriptNull), |url| URLParts(&url)))
        }
        // A DOMURLUtils setter on the record `href`: the new href.
        "__workerSetURL" => {
            let (href, component, value) = match (
                Text(runtime, &argument(0)),
                Text(runtime, &argument(1)),
                Text(runtime, &argument(2)),
            ) {
                (Ok(href), Ok(component), Ok(value)) => (href, component, value),
                _ => return Value(HostValue::Null(JavaScriptNull)),
            };
            let Ok(mut url) = Url::parse(&href) else {
                return Value(HostValue::Null(JavaScriptNull));
            };
            match component.as_str() {
                "protocol" => {
                    let _ = quirks::set_protocol(&mut url, &value);
                }
                "username" => {
                    let _ = quirks::set_username(&mut url, &value);
                }
                "password" => {
                    let _ = quirks::set_password(&mut url, &value);
                }
                "host" => {
                    let _ = quirks::set_host(&mut url, &value);
                }
                "hostname" => {
                    let _ = quirks::set_hostname(&mut url, &value);
                }
                "port" => {
                    let _ = quirks::set_port(&mut url, &value);
                }
                "pathname" => quirks::set_pathname(&mut url, &value),
                "search" => quirks::set_search(&mut url, &value),
                "hash" => quirks::set_hash(&mut url, &value),
                _ => {}
            }
            Value(HostValue::String(url.as_str().to_owned()))
        }
        // TextEncoder::encode (modules/encoding/text_encoder.cc): UTF-8.
        "__workerEncodeUTF8" => {
            let text = match Text(runtime, &argument(0)) {
                Ok(text) => text,
                Err(error) => return error,
            };
            Value(HostValue::Bytes(Arc::from(text.into_bytes())))
        }
        // TextDecoder::decode (text_decoder.cc) for UTF-8: the BOM removed
        // unless ignoreBOM, U+FFFD replacement unless fatal (null).
        "__workerDecodeUTF8" => {
            let bytes: &[u8] = match args.first() {
                Some(HostValue::Bytes(bytes)) => bytes,
                _ => &[],
            };
            let ignore_bom = matches!(args.get(1), Some(HostValue::Boolean(true)));
            let fatal = matches!(args.get(2), Some(HostValue::Boolean(true)));
            let bytes = if ignore_bom {
                bytes
            } else {
                bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
            };
            if fatal {
                return Value(match std::str::from_utf8(bytes) {
                    Ok(text) => HostValue::String(text.to_owned()),
                    Err(_) => HostValue::Null(JavaScriptNull),
                });
            }
            Value(HostValue::String(String::from_utf8_lossy(bytes).into_owned()))
        }
        // Crypto::getRandomValues' entropy (base::RandBytes).
        "__workerRandomBytes" => {
            let count = Number(runtime, &argument(0));
            let count = if count.is_finite() {
                count.clamp(0.0, 65536.0) as usize
            } else {
                0
            };
            let mut bytes = vec![0u8; count];
            match webcrypto::fill_random(state.crypto.as_deref(), &mut bytes) {
                Ok(()) => Value(HostValue::Bytes(Arc::from(bytes))),
                Err(error) => DOMFailure(error.error.Name(), error.message),
            }
        }
        _ => HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation"),
    }
}

/// The realm global host of a dedicated worker (V8's
/// DedicatedWorkerGlobalScope global object).
pub struct DedicatedWorkerGlobalScope {
    state: Rc<WorkerGlobalScopeState>,
}

impl DedicatedWorkerGlobalScope {
    pub fn new(state: Rc<WorkerGlobalScopeState>) -> Self {
        Self { state }
    }
}

impl JavaScriptHostBindings for DedicatedWorkerGlobalScope {
    fn GlobalNames(&self) -> Vec<String> {
        NATIVES.iter().copied()
            .chain(self.state.CompressionNatives().iter().copied())
            .chain(self.state.url_patterns.as_ref().map(|_| "__workerURLPattern"))
            .chain(self.state.crypto.as_ref().map(|_| "__workerWebCrypto"))
            .map(str::to_owned)
            .collect()
    }
    fn IsGlobalOperation(&self, name: &str) -> bool {
        NATIVES.contains(&name)
            || self.state.CompressionNatives().contains(&name)
            || (name == "__workerURLPattern" && self.state.url_patterns.is_some())
            || (name == "__workerWebCrypto" && self.state.crypto.is_some())
    }
    /// postMessage / structuredClone keep the transfer list's ArrayBuffers
    /// (and the message) as themselves; the byte-consuming members read
    /// ArrayBuffers as bytes.
    fn ArgumentPolicy(&self, _receiver: HostObjectId, member: &str) -> HostArgumentPolicy {
        match member {
            #[cfg(rechrom_stream_pipes)]
            "__workerCompressionTransform" => HostArgumentPolicy::Values,
            "__workerFetch"
            | "__workerFetchSync"
            | "__workerDecodeUTF8"
            | "__workerEncodeUTF8"
            | "__workerBlobURLCreate"
            | "__workerTextDecoderDecode"
            | "__workerNetwork"
            | "__workerWebCrypto"
            | "__workerURLPattern"
            | "__workerCanvas" => HostArgumentPolicy::Values,
            // The rest keep the script object itself (`__workerPlatform`'s
            // PermissionDescriptor, whose members' getters run during its
            // conversion).
            _ => HostArgumentPolicy::ValuesKeepingBuffers,
        }
    }
    fn PrepareInvocation(&mut self, call: &HostCall<'_>) -> Option<HostContinuation> {
        if call.receiver != 0
            || call.operation != HostOperation::kCall
            || call.binding.is_some()
            || !self.IsGlobalOperation(call.member)
        {
            return None;
        }
        let state = self.state.clone();
        let member = call.member.to_owned();
        let arguments = call.arguments.to_vec();
        Some(Box::new(move |runtime| {
            InvokeNative(&state, &member, &arguments, runtime)
        }))
    }
    fn Invoke(&mut self, call: &HostCall<'_>) -> HostResult {
        if call.receiver == 0
            && call.operation == HostOperation::kGet
            && self.IsGlobalOperation(call.member)
        {
            return Value(HostValue::Method(HostMethodRef {
                receiver: 0,
                name: call.member.to_owned(),
            }));
        }
        HostResult {
            handled: false,
            ..Default::default()
        }
    }
}
