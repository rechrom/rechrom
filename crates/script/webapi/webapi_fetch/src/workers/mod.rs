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
//! - [`worker_script_loader`]: WorkerClassicScriptLoader (the top-level
//!   script and importScripts' synchronous loads).
//!
//! Threads: the parent never creates an OS thread itself; the Page's
//! [`crate::doors::WorkerThreadHost`] spawns the backing thread and creates
//! the worker's runtime and transport on it. Only owned values cross
//! (serialized message bytes, URLs, error records); every script value
//! stays in the realm that created it.

#![allow(non_snake_case)]

pub mod dedicated_worker;
pub mod messaging_proxy;
pub mod worker_global_scope;
pub mod worker_script_loader;
pub mod worker_thread;

pub use dedicated_worker::{DedicatedWorker, WindowWorkersState, WorkerTaskRunner};
