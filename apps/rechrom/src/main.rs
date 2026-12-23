// Chromium identifiers keep their source spelling.
#![allow(non_snake_case)]

// Diagnostic builds alone replace Rust's global allocation entry point. The
// ordinary Release build retains the standard allocator without header overhead.
#[cfg(feature = "allocation_diagnostics")]
#[global_allocator]
static ALLOCATOR: browser_tracing::allocation::PhaseAllocator =
    browser_tracing::allocation::PhaseAllocator;

mod app;
mod begin_frame_source;
mod browser_context;
mod browser_host;
mod chrome;
mod color_chooser;
mod crash_report;
mod devtools_drag;
mod devtools_host;
mod display;
mod engine;
mod favicon;
mod file_chooser;
mod headless;
mod input;
mod input_surface_routing;
mod memory_diagnostics;
mod navigation;
mod options;
mod page_dom;
mod page_error;
mod page_presentation;
mod page_runtime;
mod presentation_runtime;
mod profile;
mod sampling_profiler;
mod screencast;
mod tabs;
mod user_agent_metadata;
mod window_runtime;
mod worker_threads;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    platform_desktop::native_crash_report::install();
    let _high_resolution_timer = platform_desktop::high_resolution_timer::HighResolutionTimer::activate();
    // BrowserMainLoop::PreEarlyInitialization sets the UI thread's default
    // type to kPresentation (content/browser/browser_main_loop.cc:579). This
    // thread receives native resize/input before the frame threads it feeds.
    let platform = platform_system::services();
    (platform.presentation_thread)();
    platform_desktop::interaction_text_settings::initialize()?;
    platform_desktop::scrollbar_theme_settings::initialize()?;
    memory_diagnostics::start_sampler();
    let Some(options) = options::Options::parse()? else {
        return Ok(());
    };
    profile::InitializeStorage(&options, || {
        platform_desktop::system_info::user_data_directory("Rechrom")
    });
    let result = run(options, platform);
    profile::ShutdownStorage();
    result
}

fn run(
    options: options::Options,
    mut platform: platform::PlatformServices,
) -> Result<(), Box<dyn std::error::Error>> {
    // The audio output Web Audio's AudioContexts open (headless keeps the
    // null device).
    if !options.headless {
        if let Some(devices) = platform_desktop::audio_output() {
            platform.media.audio = devices;
        }
    }
    // The platform video decoders a `<video>` element's player selects
    // first (Media Foundation on Windows, headless runs included).
    if let Some(decoders) = platform_desktop::video_decoders() {
        platform.media.video = decoders;
    }
    platform.user_agent = platform_desktop::system_info::user_agent_platform();
    let context = browser_context::create(platform, options.headless)?;
    // Displayless hosts never construct a native event loop or window.
    if options.headless {
        let clock = begin_frame_source::OrderedBeginFrameSource::new(|notify| {
            platform_system::vsync::timer(
                std::time::Duration::from_secs_f64(1.0 / 60.0),
                &context.platform.create_timer,
                notify,
            )
        })?;
        return headless::run(options, context, platform_desktop::headless_services(), clock);
    }
    let window_loop = platform_desktop::window::WindowLoop::new(context.platform.create_timer.clone())?;
    app::run(
        options,
        context,
        window_loop,
        platform_desktop::devtools_window::show,
    )
}

mod window_surface;
