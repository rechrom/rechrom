//! Backward edges from the fetch area to the Page, injected by the facade
//! (crates/script/webapi/README.md "Doors only for backward edges").

use crate::xml_http_request::XMLHttpRequest;
use interaction::abort::CancellableAbortTask;
use interaction::events::EventTarget;
use javascript::javascript_runtime::JavaScriptHostRuntime;
use std::rc::{Rc, Weak};
use loader::fetch::xhr_transport::{XMLHttpRequestData, XMLHttpResponseData};

/// Bound once per Window. Only owned data and thread-safe services cross to the worker.
pub struct WorkerEnvironment {
    pub images: Option<std::sync::Arc<dyn image_decoders::ImageProvider>>,
    pub stream_pipes: bool,
    pub dom_geometry: bool,
    pub canvas_encoder: Option<canvas::canvas_async_blob_creator::CanvasEncoder>,
    pub canvas_modules: webapi_bindings::bootstrap::CanvasModules,
    pub url_pattern: bool,
    pub crypto: Option<std::sync::Arc<dyn webapi_bindings::webcrypto::CryptoProvider>>,
    pub host: std::sync::Arc<dyn WorkerThreadHost>,
    pub user_agent: String,
    pub navigator_platform: Rc<str>,
    pub gzip_os_code: u8,
}

/// Posts an AbortSignal.timeout() task through the Window's task runner
/// (Blink abort_signal.cc AbortSignal::Timeout posts a delayed task on its
/// ExecutionContext). Arguments: delay in milliseconds, whether the timer nesting level is
/// high, and the task, which runs with the turn's active host runtime. The
/// returned token cancels the posted task.
pub type AbortTaskScheduler = Rc<
    dyn Fn(
        u64,
        bool,
        Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>,
    ) -> Rc<dyn CancellableAbortTask>,
>;

/// The frame's web scheduling task queues (FrameOrWorkerScheduler::
/// CreateWebSchedulingTaskQueue, frame_scheduler_impl.cc), which the
/// Window's DOMScheduler posts scheduler.postTask tasks and
/// scheduler.yield continuations to. The facade binds them to the
/// Window's task runner, whose task turn selects them by priority.
#[derive(Clone)]
pub struct WebSchedulingTaskRunner {
    /// PostDelayedCancellableTask: the queue's current priority (read at
    /// each selection: 0 user-blocking, 1 user-visible, 2 background), the
    /// delay in milliseconds, whether the queue is a continuation queue
    /// (WebSchedulingQueueType::kContinuationQueue), and the task, which
    /// runs with the turn's host runtime. Returns the task's handle.
    pub post: Rc<
        dyn Fn(Rc<dyn Fn() -> u8>, u64, bool, Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> u64,
    >,
    /// TaskHandle::Cancel.
    pub cancel: Rc<dyn Fn(u64)>,
}

/// The loader transport XMLHttpRequest and fetch() start requests on
/// (core/loader/threadable_loader.cc); the embedding supplies it.
pub use loader::fetch::xhr_transport::XMLHttpRequestTransport;

/// A native XMLHttpRequest's ThreadableLoader (core/loader/
/// threadable_loader.cc) on the Window: the facade implements it over the
/// Window's `xml_http_request::XMLHttpRequestLoader` (whose transport is
/// the embedding's) and its networking task source.
pub trait XMLHttpRequestLoaderHost {
    /// ThreadableLoader::Start of an asynchronous request with
    /// SetTimeout(`timeout_ms`, 0: none). The completion reaches `client`
    /// from the Window's networking task as
    /// `XMLHttpRequest::DidFinishLoading` / `DidFail` / `DidTimeout`, with
    /// the returned loader id. Never calls back synchronously.
    fn Start(
        &self,
        client: Weak<XMLHttpRequest>,
        request: XMLHttpRequestData,
        timeout_ms: u32,
    ) -> u64;
    /// ThreadableLoader::SetTimeout of in-flight loader `id`, measured from
    /// its start (XMLHttpRequest::setTimeout).
    fn SetTimeout(&self, id: u64, timeout_ms: u32);
    /// ThreadableLoader::Cancel: the completion is dropped.
    fn Cancel(&self, id: u64);
    /// kRequestSynchronously: block until the response, no task runs and
    /// no event is dispatched meanwhile (xml_http_request.cc:1097-1159).
    fn LoadSynchronously(&self, request: XMLHttpRequestData) -> Result<XMLHttpResponseData, String>;
}

/// The embedding's worker thread service (Blink Platform::CreateThread for a
/// WorkerBackingThread, the per-thread v8::Isolate WorkerBackingThread::
/// InitializeOnBackingThread creates, and the cloned URLLoaderFactory of the
/// worker's WorkerFetchContext; core/workers/worker_backing_thread.cc,
/// dedicated_worker.cc:597-617 CreateWebWorkerFetchContext). The Page
/// assembly injects it; WebAPI never creates an OS thread on its own.
///
/// `SpawnWorkerThread` runs on the parent's thread; `CreateWorkerRuntime`
/// and `CreateWorkerTransport` run on the new worker thread (a QuickJS
/// runtime, like a v8::Isolate, is single-threaded and never crosses).
pub trait WorkerThreadHost: Send + Sync {
    /// Start `body` on a new OS thread named `name` (WorkerThread::Start's
    /// backing thread). An error leaves the worker unstarted.
    fn SpawnWorkerThread(
        &self,
        name: String,
        body: Box<dyn FnOnce() + Send>,
    ) -> std::io::Result<()>;
    /// A new script runtime for the calling worker thread (one isolate per
    /// worker thread).
    fn CreateWorkerRuntime(&self) -> Box<dyn javascript::javascript_runtime::JavaScriptRuntime>;
    /// The worker's network transport (WorkerFetchContext's
    /// URLLoaderFactory), created on the worker thread; `None` when the
    /// embedding gives workers no network.
    fn CreateWorkerTransport(&self) -> Option<Box<dyn XMLHttpRequestTransport>>;
    /// The parent document thread's wake, callable from a worker thread:
    /// DedicatedWorkerObjectProxy posts each parent task (a message, an
    /// error report, a script fetch failure) to the parent ExecutionContext's
    /// task runner (dedicated_worker_object_proxy.cc:64-128,
    /// PostCrossThreadTask). The worker queues the task's data and calls
    /// this; the embedding's document event loop then runs a Page task turn,
    /// whose Window turn takes the queued tasks. The same wake the Page's
    /// network and compilation completions use (`URLWakeCallback`).
    fn DocumentThreadWake(&self) -> std::sync::Arc<dyn Fn() + Send + Sync>;
    /// NavigatorConcurrentHardware::hardwareConcurrency
    /// (base::SysInfo::NumberOfProcessors), supplied by the embedding.
    fn HardwareConcurrency(&self) -> u32;
    /// The worker's canvas services, created on the worker thread (the
    /// CanvasResourceProvider factory OffscreenCanvasRenderingContext2D
    /// draws into, and the worker's own FontSelector / FontCache, as Blink's
    /// WorkerGlobalScope has its own). `None`: the worker has no 2D canvas
    /// backend (its getContext('2d') answers null).
    fn CreateWorkerCanvasServices(&self) -> Option<WorkerCanvasServices> {
        None
    }
}

/// The canvas services of one worker thread
/// ([`WorkerThreadHost::CreateWorkerCanvasServices`]).
pub struct WorkerCanvasServices {
    /// The 2D canvas resource provider factory (the raster service's
    /// CanvasResourceProvider playback).
    pub backend: Rc<dyn canvas::canvas_2d::Canvas2DBackendFactory>,
    /// The worker's text services: an OffscreenCanvas in a worker has no
    /// element, so only its `ResolveFont` (setFont over the default style,
    /// CanvasFontCache::GetFontUsingDefaultStyle) and `ShapeText`
    /// (PlainTextPainter over the worker's FontCache) are read. `None`: the
    /// worker's canvases draw no text (fillText draws nothing,
    /// measureText measures zero).
    pub text: Option<Rc<dyn canvas::canvas_2d::Canvas2DHost>>,
}

/// ProgressEvent::Create's values (core/events/progress_event.cc).
#[derive(Clone, Copy, Debug)]
pub struct XMLHttpRequestProgress {
    pub length_computable: bool,
    pub loaded: u64,
    pub total: u64,
}

/// Dispatches an XMLHttpRequest event at the request's or its upload's
/// EventTarget (XMLHttpRequestProgressEventThrottle / EventTarget::
/// DispatchEvent), synchronously, in the current script invocation: the
/// facade's listener invocation. `progress` is None for `readystatechange`
/// (a plain Event). The native state is not borrowed while listeners run;
/// they may reenter open() / send() / abort().
pub trait XMLHttpRequestEventDispatcher {
    fn DispatchEvent(
        &self,
        target: &Rc<EventTarget>,
        event_type: &'static str,
        progress: Option<XMLHttpRequestProgress>,
    );
}
