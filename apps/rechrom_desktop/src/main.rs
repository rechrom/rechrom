// Chromium identifiers keep their source spelling.
#![allow(non_snake_case)]

// A process counter around the selected backend. Browser instances get
// their own allocators through Options, independently of this observer.
#[cfg(feature = "allocation_diagnostics")]
#[global_allocator]
static ALLOCATOR: memory_allocator::GlobalHeap<browser_tracing::allocation::PhaseAllocator> =
    memory_allocator::GlobalHeap::new(browser_tracing::allocation::PhaseAllocator);
// Ordinary builds use mimalloc's size-class allocator: the Windows heap
// (RtlAllocateHeap/RtlFreeHeap) was ~8% of the document thread on script-heavy
// pages, where QuickJS and the engines allocate through Rust's global
// allocator.
#[cfg(not(feature = "allocation_diagnostics"))]
#[global_allocator]
static ALLOCATOR: memory_allocator::GlobalHeap<mimalloc::MiMalloc> =
    memory_allocator::GlobalHeap::new(mimalloc::MiMalloc);

mod cli;
mod memory_diagnostics;
#[cfg(feature = "devtools-remote")]
mod remote;
#[cfg(feature = "cdp")]
mod sampling_profiler;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    platform_desktop::native_crash_report::install();
    let _high_resolution_timer =
        platform_desktop::high_resolution_timer::HighResolutionTimer::activate();
    // BrowserMainLoop::PreEarlyInitialization sets the UI thread's default
    // type to kPresentation (content/browser/browser_main_loop.cc:579). This
    // thread receives native resize/input before the frame threads it feeds.
    let mut context_options = platform_system::options();
    (context_options.presentation_thread)();
    platform_desktop::interaction_text_settings::initialize()?;
    platform_desktop::scrollbar_theme_settings::initialize()?;
    let Some((mut options, headless, port)) = cli::parse()? else {
        return Ok(());
    };
    // This standalone process owns one browser root. Native embedders
    // with multiple windows can keep the enclosing capture at group level.
    options.memory_allocator =
        browser_app::MemoryAllocator::with_heap_capture("Browser", || ALLOCATOR.usage());
    memory_diagnostics::start_sampler(options.memory_allocator.clone(), context_options.memory.clone());
    if !headless && options.user_data_dir.is_none() {
        options.user_data_dir = platform_desktop::system_info::user_data_directory("Rechrom");
    }
    if !headless {
        options.working_directory = Some(std::env::current_dir()?);
        // The full-size macOS content view extends beneath the window buttons.
        #[cfg(target_os = "macos")]
        if let Some(strip) = options
            .layout
            .as_mut()
            .and_then(|layout| layout.tab_strip.as_mut())
        {
            strip.leading_inset = 92;
        }
    }
    #[cfg(feature = "cdp")]
    let ready = {
        #[cfg(feature = "devtools-remote")]
        let initialize = context_options.presentation_thread.clone();
        move |endpoint: browser_app::CdpEndpoint| {
            let endpoint =
                endpoint.with_sampling_profiler(std::sync::Arc::new(sampling_profiler::handle));
            #[cfg(feature = "devtools-remote")]
            if let Some(port) = port {
                remote::serve(port, endpoint, initialize)?;
            }
            #[cfg(not(feature = "devtools-remote"))]
            let _ = (endpoint, port);
            Ok(())
        }
    };
    #[cfg(not(feature = "cdp"))]
    let _ = port;
    // The audio output Web Audio's AudioContexts open (headless keeps the
    // null device).
    if !headless {
        context_options.media.audio = platform_desktop::audio_output();
    }
    // The platform video decoders a `<video>` element's player selects
    // first (Media Foundation on Windows, headless runs included).
    context_options.media.video = platform_desktop::video_decoders();
    context_options.user_agent = platform_desktop::system_info::user_agent_platform();
    let create_timer = context_options.create_timer.clone();
    let session = browser_app::BrowserSession::new(options, context_options, headless)?;
    let renderer = browser_app::BrowserRenderer::new(
        session.page_thread_scheduler(),
        session.compositor_thread()?,
        session.raster_executor(),
    );
    let browser = browser_app::BrowserApp::new(session, renderer);
    if headless {
        let services = platform_desktop::headless_services();
        let connect = |notify| {
            platform_system::vsync::timer(
                std::time::Duration::from_secs_f64(1.0 / 60.0),
                &create_timer,
                notify,
            )
        };
        #[cfg(feature = "cdp")]
        return browser.run_headless_with_cdp(services, connect, ready);
        #[cfg(not(feature = "cdp"))]
        return browser.run_headless(services, connect);
    }
    let events = platform_desktop::window::WindowLoop::new(create_timer)?;
    #[cfg(feature = "cdp")]
    return browser.run_with_cdp(events, ready);
    #[cfg(not(feature = "cdp"))]
    browser.run(events)
}
