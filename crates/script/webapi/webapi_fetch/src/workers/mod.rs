//! Dedicated workers (Chromium third_party/blink/renderer/core/workers at
//! 6c1d401f): the Worker object in its parent Window and the worker thread
//! with its own script runtime and DedicatedWorkerGlobalScope.
//!
//! The Chromium structure, one module per class family:
//!
//! - [`dedicated_worker`]: DedicatedWorker (dedicated_worker.cc), the
//!   `Worker` interface object of the parent Window's wrapper store: its
//!   constructor (AbstractWorker::ResolveURL, DedicatedWorker::Create /
//!   Start), postMessage, terminate, ContextDestroyed, and the parent-side
//!   tasks of DedicatedWorkerMessagingProxy (PostMessageToWorkerObject,
//!   DispatchErrorEvent, DidFailToFetchScript) that dispatch at the
//!   Worker's EventTarget.
//! - [`messaging_proxy`]: the thread-crossing halves.
//!   DedicatedWorkerMessagingProxy / ThreadedMessagingProxyBase (parent
//!   side: PostMessageToWorkerGlobalScope, TerminateGlobalScope,
//!   HasPendingActivity) and DedicatedWorkerObjectProxy (worker side:
//!   PostMessageToWorkerObject, ReportException, DidFailToFetchClassicScript)
//!   over one shared [`messaging_proxy::WorkerChannels`].
//! - [`worker_thread`]: WorkerThread / DedicatedWorkerThread: the backing
//!   thread's body (InitializeOnWorkerThread, FetchAndRunClassicScript,
//!   the worker event loop's task selection, PrepareForShutdown).
//! - [`worker_global_scope`]: WorkerGlobalScope /
//!   DedicatedWorkerGlobalScope: the realm global host of the worker's
//!   runtime, its native members and its bootstrap script.
//! - [`worker_task_queue`]: the worker thread's EnqueueOrders, the tasks
//!   the global scope posts to its own task runners and its web scheduling
//!   task queues (WorkerSchedulerImpl::CreateWebSchedulingTaskQueue).
//! - [`worker_platform`]: the worker's scheduler, Web Locks (one process
//!   lock table with the Windows), Permissions and StorageManager natives.
//! - [`worker_script_loader`]: WorkerClassicScriptLoader (the top-level
//!   script and importScripts' synchronous loads).
//! - [`worker_module_map`]: the worker's Modulator / ModuleMap /
//!   ModuleTreeLinker / WorkerModuleScriptFetcher: module workers'
//!   top-level tree and dynamic import() on the worker thread.
//! - [`worker_url_pattern`]: URLPattern's natives in the worker realm (the
//!   Window's `url_pattern::URLPattern` under `worker_url_pattern.js`).
//! - [`worker_canvas`]: OffscreenCanvas, OffscreenCanvasRenderingContext2D,
//!   ImageBitmap, ImageBitmapRenderingContext, createImageBitmap, Path2D and
//!   DedicatedWorkerGlobalScope.requestAnimationFrame over the `canvas`
//!   engine on the worker thread (the bootstrap part `worker_canvas.js`,
//!   which also installs ImageData and the DOMMatrix / DOMPoint / DOMRect /
//!   DOMQuad geometry interfaces). A canvas transferred from a placeholder
//!   canvas pushes its frames to the placeholder from this thread; the
//!   parent Window forwards its BeginFrames to a worker that asked for one.
//! - [`cross_thread_port`]: the mojo message pipe of a MessagePort whose
//!   ends live on different threads (MessagePortDescriptorPair), and
//!   [`port_bridge`], the Window side of such a pipe (a Window port
//!   transferred to or from a worker).
//!
//! Threads: the parent never creates an OS thread itself; the Page's
//! [`crate::doors::WorkerThreadHost`] spawns the backing thread and creates
//! the worker's runtime and transport on it. Only owned values cross
//! (serialized message bytes, MessagePort pipe ends, URLs, error records,
//! the shared Blob URL registry); every script value stays in the realm
//! that created it.

#![allow(non_snake_case)]

pub mod cross_thread_port;
pub mod dedicated_worker;
pub mod messaging_proxy;
pub mod port_bridge;
pub mod worker_canvas;
#[cfg(rechrom_stream_pipes)]
pub mod worker_compression;
pub mod worker_global_scope;
pub mod worker_module_map;
pub mod worker_network;
pub mod worker_platform;
pub mod worker_script_loader;
pub mod worker_task_queue;
pub mod worker_thread;
pub mod worker_url_pattern;

pub use dedicated_worker::{DedicatedWorker, WindowWorkersState};
pub use crate::idl::{WORKER_BOOTSTRAP_SOURCE, WORKER_INTERFACES};
