//! One profile, its services and the configuration for opening windows.
use crate::{CompositorScheduler, MainScheduler, Options};
use browser_profile::BrowserProfile;
use browser_window::Offscreen;
use std::{io, sync::Arc};

/// One profile and the live browser context built against its stores.
pub struct BrowserSession {
    pub(crate) options: Options,
    context: Arc<browser::BrowserContext>,
    pub(crate) offscreen: Option<Offscreen>,
    _profile: BrowserProfile,
}

impl BrowserSession {
    /// Resolve profile-scoped services once. Headless hosts use the
    /// headless user agent and validate their offscreen viewport up front.
    pub fn new(
        options: Options,
        platform: platform::ContextOptions,
        headless: bool,
    ) -> io::Result<Self> {
        options.validate_layout()?;
        let offscreen = headless
            .then(|| {
                Offscreen::new(
                    options.width,
                    options.height,
                    options.device_scale_factor,
                    options.layout,
                )
            })
            .transpose()?;
        let profile = BrowserProfile::new(options.user_data_dir.as_deref());
        let context = create_context(platform, &options, headless, &profile)?;
        Ok(Self {
            options,
            context,
            offscreen,
            _profile: profile,
        })
    }

    /// Initialize document-thread storage against this profile's allocation tree.
    pub fn main_scheduler(&self) -> MainScheduler {
        let context = self.context();
        let platform_init = context.options.presentation_thread.clone();
        let layout_heap = context.memory_allocator.child("LayoutHeap");
        let user_agent = context.memory_allocator.child("UserAgentStyleSheets");
        let call_frames = context.memory_allocator.child("QuickJSCallFrames");
        let document_init = Arc::new(move || {
            if layout_heap.is_enabled() {
                foundation::InitializeLayoutHeap(layout_heap.clone());
                browser::InitializeUserAgentStyleSheets(user_agent.clone());
                javascript::InitializeQuickJsCallFrames(call_frames.clone());
            }
            platform_init();
        });
        MainScheduler::new(self.options.main_thread_policy, document_init)
    }

    pub fn compositor_scheduler(&self) -> io::Result<CompositorScheduler> {
        CompositorScheduler::new(self.context.options.presentation_thread.clone())
    }

    pub fn raster_executor(&self) -> Arc<dyn crate::Executor> {
        self.context.threads.raster_executor.clone()
    }

    pub fn context(&self) -> &Arc<browser::BrowserContext> {
        &self.context
    }
}

fn create_context(
    mut context_options: platform::ContextOptions,
    app: &Options,
    headless: bool,
    profile: &BrowserProfile,
) -> io::Result<Arc<browser::BrowserContext>> {
    if let Some(provider) = &app.fonts {
        context_options.fonts = provider.create_services().into();
    } else {
        context_options.fonts.resolve();
    }
    let network = profile.network(&context_options, headless, app.user_agent.as_deref())?;
    let mut features = (app.features)(profile.path());
    if app.memory_allocator.is_enabled() {
        context_options.fonts.decoded_allocator = app.memory_allocator.child("DecodedFonts");
        features
            .web_api
            .set_source_allocator(app.memory_allocator.child("WebIDL"));
    }
    Ok(Arc::new(browser::BrowserContext {
        memory_allocator: app.memory_allocator.clone(),
        code_cache: Some(Arc::new(browser::page::GeneratedCodeCache::new(
            profile.code_cache().map(ToOwned::to_owned),
            app.memory_allocator.child("CodeCache"),
        ))),
        script: app.script.clone(),
        intl: app.intl.clone(),
        wasm: app.wasm.clone(),
        crypto: app.crypto.clone(),
        media: app.media.clone(),
        images: app.images.clone(),
        features,
        network,
        threads: page_threads(&context_options)?,
        options: context_options,
    }))
}

/// Product composition supplies process-wide execution services. Page state
/// remains independent; only finite background work runs on these shared
/// workers, as it does on Chromium's browser/renderer worker pools.
fn page_threads(
    context_options: &platform::ContextOptions,
) -> io::Result<browser::page::PageThreads> {
    let inline = std::env::var("RECHROM_EXECUTOR").as_deref() == Ok("inline");
    let (executor, script_compile_executor, compositor_executor, raster_executor): (
        Arc<dyn executor::Executor>,
        Arc<dyn executor::Executor>,
        Arc<dyn executor::Executor>,
        Arc<dyn executor::Executor>,
    ) = if inline {
        let executor = executor::inline();
        (
            executor.clone(),
            executor.clone(),
            executor.clone(),
            executor,
        )
    } else {
        // Match Chromium's scheduling boundary: impl input and frame
        // scheduling have a dedicated sequence, while raster playback uses a
        // worker pool. ScriptStreamer posts compile work to worker_pool rather
        // than the image-decode sequence (script_streamer.cc:1104-1109), so a
        // document with several large bundles cannot make decode or compile
        // wait behind the other class of work.
        let parallelism = context_options
            .available_parallelism
            .map_or(2, std::num::NonZeroUsize::get);
        let compile_lanes = script_compile_lanes(parallelism);
        let raster_lanes = renderer_raster_lanes(parallelism);
        use browser_renderer::stack::{COMPOSITOR, RENDER, SCRIPT};
        let pool = |name: &str,
                    stack_bytes,
                    lanes,
                    initialize: platform::ThreadInitializer|
         -> io::Result<Arc<dyn executor::Executor>> {
            Ok(Arc::new(executor::PoolExecutor::new_with_timer(
                name,
                stack_bytes,
                lanes,
                initialize,
                (context_options.create_timer)()?,
            )?))
        };
        (
            pool("page-work", RENDER, 2, Arc::new(|| {}))?,
            pool(
                "page-script-compile",
                SCRIPT,
                compile_lanes,
                Arc::new(|| {}),
            )?,
            pool(
                "page-compositor",
                COMPOSITOR,
                1,
                context_options.presentation_thread.clone(),
            )?,
            pool("page-raster", RENDER, raster_lanes, Arc::new(|| {}))?,
        )
    };
    Ok(browser::page::PageThreads {
        raster: true,
        decode: true,
        scriptCompile: true,
        executor,
        script_compile_executor,
        compositor_executor,
        raster_executor,
        // Bound per document with its wake by create_document.
        workers: None,
    })
}

// Chromium's worker pool scales with the machine, while the renderer main and
// compositor sequences remain independently runnable. Bound the embedder pool
// so background compilation gains parallel progress without creating one
// large-stack thread per logical core on very large hosts.
fn script_compile_lanes(parallelism: usize) -> usize {
    parallelism.saturating_sub(2).clamp(2, 8)
}

// Source: content/browser/gpu/compositor_util.cc,
// NumberOfRendererRasterThreads. Desktop Chromium uses half the logical
// processors and clamps the pool to one through four workers. In particular,
// do not occupy every core with tile playback: the document and compositor
// sequences must remain runnable while foreground raster work fills coverage.
fn renderer_raster_lanes(parallelism: usize) -> usize {
    (parallelism / 2).clamp(1, 4)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn script_compile_pool_leaves_main_and_compositor_capacity() {
        assert_eq!(script_compile_lanes(1), 2);
        assert_eq!(script_compile_lanes(4), 2);
        assert_eq!(script_compile_lanes(10), 8);
        assert_eq!(script_compile_lanes(64), 8);
    }

    #[test]
    fn raster_pool_matches_chromium_desktop_bounds() {
        assert_eq!(renderer_raster_lanes(1), 1);
        assert_eq!(renderer_raster_lanes(8), 4);
        assert_eq!(renderer_raster_lanes(64), 4);
    }
}
