//! The embedding's dedicated worker threads (`browser::page::
//! WorkerThreadHost`): Chromium's renderer creates each WorkerThread's
//! backing thread through Platform::CreateThread (core/workers/
//! worker_backing_thread.cc), gives it its own v8::Isolate and hands the
//! worker a WorkerFetchContext over a clone of the renderer's
//! URLLoaderFactory (dedicated_worker.cc:597-617). Here each worker gets a
//! named OS thread, a fresh QuickJS runtime created on that thread and an
//! HTTP transport over the same network options (and cookie store) as the
//! Page's.

use std::io;
use std::sync::Arc;

/// The renderer's worker thread stack: the same budget the Page's script
/// thread uses (an 8 MiB VM stack inside a 16 MiB thread).
const WORKER_THREAD_STACK_BYTES: usize = 16 * 1024 * 1024;
const WORKER_VM_STACK_BYTES: usize = 8 * 1024 * 1024;

pub(crate) struct WorkerThreads {
    options: loader::network::DefaultURLLoaderOptions,
    locale: Arc<dyn platform::host::LocaleProvider>,
    fonts: platform::font::FontServices,
    available_parallelism: Option<std::num::NonZeroUsize>,
    /// The Page's document thread wake (`page_runtime`'s
    /// `loading_wake_callback`: a `Command::Wake` on the document queue,
    /// whose turn runs `Page::RunTask`).
    document_wake: loader::network::URLWakeCallback,
}

impl WorkerThreads {
    pub(crate) fn new(
        options: loader::network::DefaultURLLoaderOptions,
        locale: Arc<dyn platform::host::LocaleProvider>,
        fonts: platform::font::FontServices,
        available_parallelism: Option<std::num::NonZeroUsize>,
        document_wake: loader::network::URLWakeCallback,
    ) -> Arc<Self> {
        Arc::new(Self {
            options,
            locale,
            fonts,
            available_parallelism,
            document_wake,
        })
    }
}

#[allow(non_snake_case)]
impl browser::page::WorkerThreadHost for WorkerThreads {
    fn SpawnWorkerThread(&self, name: String, body: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        std::thread::Builder::new()
            .name(name)
            .stack_size(WORKER_THREAD_STACK_BYTES)
            .spawn(body)
            .map(|_| ())
    }
    fn CreateWorkerRuntime(&self) -> Box<dyn javascript::javascript_runtime::JavaScriptRuntime> {
        Box::new(
            javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime::with_max_stack_size(
                WORKER_VM_STACK_BYTES,
            )
            .with_intl_environment(
                javascript::quickjs_javascript_runtime::IntlEnvironment {
                    default_time_zone: self.locale.time_zone(),
                },
            ),
        )
    }
    fn CreateWorkerTransport(
        &self,
    ) -> Option<Box<dyn loader::fetch::xhr_transport::XMLHttpRequestTransport>> {
        loader::fetch::xhr_transport::CreateHTTPXMLHttpRequestTransport(&self.options).ok()
    }
    /// A worker's post to its parent wakes the Page's document loop the
    /// way a network completion does (Chromium's PostCrossThreadTask onto
    /// the parent's task runner wakes the main thread's sequence manager).
    fn DocumentThreadWake(&self) -> Arc<dyn Fn() + Send + Sync> {
        self.document_wake.clone()
    }
    fn HardwareConcurrency(&self) -> u32 {
        self.available_parallelism
            .map_or(1, |count| u32::try_from(count.get()).unwrap_or(u32::MAX))
    }
    /// The worker's OffscreenCanvas backend and FontCache, created on the
    /// worker thread (the renderer's raster service and a worker
    /// FontSelector over the platform fonts).
    fn CreateWorkerCanvasServices(&self) -> Option<browser::page::WorkerCanvasServices> {
        Some(browser::page::CreateWorkerCanvasServicesWithFonts(
            &self.fonts,
        ))
    }
}
