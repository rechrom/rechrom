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
// HTTP transport over the same network options (and cookie store) as the
// Page's.

use javascript::{RuntimeOptions, ScriptRuntimeProvider};
use std::io;
use std::sync::Arc;

struct WorkerThreads {
    options: loader::network::DefaultURLLoaderOptions,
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
    fn CreateWorkerRuntime(&self) -> Box<dyn javascript::javascript_runtime::JavaScriptRuntime> {
        let memory_allocator = self.runtime_options.memory_allocator.child("Worker");
        // This backing thread owns its own call frames, just as the
        // renderer's document sequence owns its shared arena.
        if memory_allocator.is_enabled() {
            javascript::InitializeQuickJsCallFrames(memory_allocator.child("QuickJSCallFrames"));
        }
        self.provider.create_runtime(RuntimeOptions {
            memory_allocator,
            max_stack_size: Some(browser_renderer::stack::VM),
            ..self.runtime_options.clone()
        })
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
        (browser::web_modules::Canvas2D::AVAILABLE && browser::web_modules::OffscreenCanvas::AVAILABLE)
            .then(|| browser::page::CreateWorkerCanvasServicesWithFonts(&self.fonts))
    }
}
