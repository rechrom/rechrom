//! Application presets. Custom embedders can compose the same modules
//! directly, without reaching the full preset in the final link.
pub use browser::web_modules::*;
use browser::WebFeatures;

/// Standard thread service, using the embedding's transport, fonts and wake.
pub fn dedicated_worker() -> DedicatedWorker {
    DedicatedWorker(create_worker_threads)
}

pub fn full(profile: Option<&std::path::Path>) -> WebFeatures {
    let mut features = WebFeatures::new()
        .with(WebGPU)
        .with(WebGL)
        .with(IndexedDB::new(profile))
        .with(WebAudio)
        .with(dedicated_worker());
    features.web_api.register(foundation::WEB_MODULES.api);
    features
}

/// Register the embedding's selected IDL families without the full preset's
/// GPU, database, audio or worker services.
pub fn selected(profile: Option<&std::path::Path>) -> WebFeatures {
    let mut features = minimal(profile);
    features.web_api.register(foundation::WEB_MODULES.api);
    features
}

pub fn minimal(_: Option<&std::path::Path>) -> WebFeatures {
    WebFeatures::new()
}

// The embedding's dedicated worker threads (`browser::page::
// WorkerThreadHost`): Chromium's renderer creates each WorkerThread's
// backing thread through Platform::CreateThread (core/workers/
// worker_backing_thread.cc), gives it its own v8::Isolate and hands the
// worker a WorkerFetchContext over a clone of the renderer's
// URLLoaderFactory (dedicated_worker.cc:597-617). Here each worker gets a
// named OS thread, a fresh script runtime created on that thread and an
// selected transport over the same network options (and cookie store) as the
// Page's.

use browser::{JavaScriptRuntime, RuntimeOptions, ScriptRuntimeProvider, WorkerTransportFactory};
use std::io;
use std::sync::Arc;

struct WorkerThreads {
    options: loader::network::DefaultURLLoaderOptions,
    transport: WorkerTransportFactory,
    provider: Arc<dyn ScriptRuntimeProvider>,
    runtime_options: RuntimeOptions,
    fonts: platform::font::FontServices,
    available_parallelism: Option<std::num::NonZeroUsize>,
    /// The Page's document thread wake (`controller::document`'s
    /// `loading_wake_callback`: a `Command::Wake` on the document queue,
    /// whose turn runs `Page::RunTask`).
    document_wake: loader::network::URLWakeCallback,
}

fn create_worker_threads(
    context: &browser::BrowserContext,
    provider: Arc<dyn ScriptRuntimeProvider>,
    runtime_options: RuntimeOptions,
    document_wake: loader::network::URLWakeCallback,
) -> Arc<dyn browser::page::WorkerThreadHost> {
    Arc::new(WorkerThreads {
        options: context.network.clone(),
        transport: context.features.worker_transport,
        provider,
        runtime_options,
        fonts: context.options.fonts.resolve().clone(),
        available_parallelism: context.options.available_parallelism,
        document_wake,
    })
}

#[allow(non_snake_case)]
impl browser::page::WorkerThreadHost for WorkerThreads {
    fn SpawnWorkerThread(&self, name: String, body: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        std::thread::Builder::new()
            .name(name)
            .stack_size(browser_renderer::stack::SCRIPT)
            .spawn(body)
            .map(|_| ())
    }
    fn CreateWorkerRuntime(&self) -> Box<dyn JavaScriptRuntime> {
        let memory_allocator = self.runtime_options.memory_allocator.child("Worker");
        self.provider.initialize_thread(&memory_allocator);
        self.provider.create_runtime(RuntimeOptions {
            memory_allocator,
            max_stack_size: Some(browser_renderer::stack::VM),
            ..self.runtime_options.clone()
        })
    }
    fn CreateWorkerTransport(
        &self,
    ) -> Option<Box<dyn loader::fetch::xhr_transport::XMLHttpRequestTransport>> {
        (self.transport)(&self.options)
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
        (browser::web_modules::Canvas2D::AVAILABLE && browser::web_modules::OffscreenCanvas::AVAILABLE)
            .then(|| browser::page::CreateWorkerCanvasServicesWithFonts(&self.fonts))
    }
}

#[test]
fn selected_provider_owns_both_threads_and_worker_transport_can_be_disabled() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Provider(AtomicUsize);
    impl ScriptRuntimeProvider for Provider {
        fn initialize_thread(&self, _: &browser::MemoryAllocator) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }

        fn create_runtime(&self, options: RuntimeOptions) -> Box<dyn JavaScriptRuntime> {
            assert_eq!(self.0.load(Ordering::SeqCst), 2);
            browser::QuickJsProvider.create_runtime(options)
        }
    }

    let provider = Arc::new(Provider(AtomicUsize::new(0)));
    let mut context = browser::BrowserContext::with_script_provider(Some(provider.clone()));
    context.features.worker_transport = |_| None;
    let initialize = context.document_thread_initializer();
    std::thread::spawn(move || initialize()).join().unwrap();
    assert_eq!(provider.0.load(Ordering::SeqCst), 1);
    let worker = create_worker_threads(&context, provider.clone(), Default::default(), Arc::new(|| {}));
    std::thread::Builder::new()
        .stack_size(browser_renderer::stack::SCRIPT)
        .spawn(move || {
            assert!(worker.CreateWorkerTransport().is_none());
            drop(worker.CreateWorkerRuntime());
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(provider.0.load(Ordering::SeqCst), 2);
}
