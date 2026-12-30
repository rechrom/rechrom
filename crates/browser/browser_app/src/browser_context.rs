//! Product defaults for the shared services injected into the browser host.
use std::{io, sync::Arc};

pub(crate) fn create(
    mut context_options: platform::ContextOptions,
    app: &crate::Options,
    headless: bool,
    profile: &crate::profile::Profile,
) -> io::Result<Arc<browser::BrowserContext>> {
    if let Some(provider) = &app.fonts {
        context_options.fonts = provider.create_services().into();
    } else {
        context_options.fonts.resolve();
    }
    let mut options = loader::network::DefaultURLLoaderOptions::default();
    // One cookie store per profile: StoragePartitionImpl's NetworkContext
    // owns the URLRequestContext whose cookie_store every renderer's
    // RestrictedCookieManager and every URLLoader of that partition use
    // (services/network/network_context.cc). A navigation's new Page reads
    // and writes the same store as the Page it replaces.
    options.backend = context_options.http.clone();
    options.cookie_store = Some(profile.cookies.clone());
    // Keep the process-wide admission window bounded. Letting every discovered
    // subresource enter one HTTP/2 connection at once can exhaust the peer's
    // active stream window: late critical resources receive headers but never
    // make body progress. The scheduler partitions these slots by priority, so
    // fonts and render-blocking CSS still bypass ordinary scripts and media.
    options.max_parallel_requests = 32;
    options.trace_requests = std::env::var_os("BROWSER_APP_TRACE_NETWORK").is_some();
    crate::user_agent_metadata::configure(
        &mut options,
        &context_options.user_agent,
        headless,
        app.user_agent.as_deref(),
    )?;
    let mut features = (app.features)(profile.path.as_deref());
    if app.memory_allocator.is_enabled() {
        context_options.fonts.decoded_allocator = app.memory_allocator.child("DecodedFonts");
        features.web_api.set_source_allocator(app.memory_allocator.child("WebIDL"));
    }
    Ok(Arc::new(browser::BrowserContext {
        memory_allocator: app.memory_allocator.clone(),
        code_cache: Some(Arc::new(browser::page::GeneratedCodeCache::new(
            profile.code_cache.clone(),
            app.memory_allocator.child("CodeCache"),
        ))),
        script: app.script.clone(),
        intl: app.intl.clone(),
        wasm: app.wasm.clone(),
        crypto: app.crypto.clone(),
        media: app.media.clone(),
        images: app.images.clone(),
        features,
        network: options,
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
        let parallelism = context_options.available_parallelism.map_or(2, std::num::NonZeroUsize::get);
        let compile_lanes = script_compile_lanes(parallelism);
        let raster_lanes = renderer_raster_lanes(parallelism);
        use crate::thread_stack::{COMPOSITOR, RENDER, SCRIPT};
        let pool = |name: &str, stack_bytes, lanes, initialize: platform::ThreadInitializer| -> io::Result<Arc<dyn executor::Executor>> {
            Ok(Arc::new(executor::PoolExecutor::new_with_timer(
                name, stack_bytes, lanes, initialize, (context_options.create_timer)()?,
            )?))
        };
        (
            pool("page-work", RENDER, 2, Arc::new(|| {}))?,
            pool("page-script-compile", SCRIPT, compile_lanes, Arc::new(|| {}))?,
            pool("page-compositor", COMPOSITOR, 1, context_options.presentation_thread.clone())?,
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
