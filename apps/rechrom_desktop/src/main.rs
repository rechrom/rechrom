// Chromium identifiers keep their source spelling.
#![allow(non_snake_case)]

// Diagnostic builds alone replace Rust's global allocation entry point. The
// ordinary Release build retains the standard allocator without header overhead.
#[cfg(feature = "allocation_diagnostics")]
#[global_allocator]
static ALLOCATOR: browser_tracing::allocation::PhaseAllocator =
    browser_tracing::allocation::PhaseAllocator;
// Ordinary builds use mimalloc's size-class allocator: the Windows heap
// (RtlAllocateHeap/RtlFreeHeap) was ~8% of the document thread on script-heavy
// pages, where QuickJS and the engines allocate through Rust's global
// allocator.
#[cfg(not(feature = "allocation_diagnostics"))]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod cli;
mod memory_diagnostics;
mod sampling_profiler;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    platform_desktop::native_crash_report::install();
    let _high_resolution_timer =
        platform_desktop::high_resolution_timer::HighResolutionTimer::activate();
    // BrowserMainLoop::PreEarlyInitialization sets the UI thread's default
    // type to kPresentation (content/browser/browser_main_loop.cc:579). This
    // thread receives native resize/input before the frame threads it feeds.
    let mut platform = platform_system::services();
    (platform.presentation_thread)();
    platform_desktop::interaction_text_settings::initialize()?;
    platform_desktop::scrollbar_theme_settings::initialize()?;
    memory_diagnostics::start_sampler();
    let Some((mut options, headless)) = cli::parse()? else {
        return Ok(());
    };
    if !headless && options.user_data_dir.is_none() {
        options.user_data_dir = platform_desktop::system_info::user_data_directory("Rechrom");
    }
    if !headless {
        options.working_directory = Some(std::env::current_dir()?);
        options.show_devtools = Some(platform_desktop::devtools_window::show);
    }
    sampling_profiler::attach();
    // The audio output Web Audio's AudioContexts open (headless keeps the
    // null device).
    if !headless {
        platform.media.audio = platform_desktop::audio_output();
    }
    // The platform video decoders a `<video>` element's player selects
    // first (Media Foundation on Windows, headless runs included).
    platform.media.video = platform_desktop::video_decoders();
    platform.user_agent = platform_desktop::system_info::user_agent_platform();
    let create_timer = platform.create_timer.clone();
    if headless {
        return browser_app::run_headless(
            options,
            platform,
            platform_desktop::headless_services(),
            |notify| {
                platform_system::vsync::timer(
                    std::time::Duration::from_secs_f64(1.0 / 60.0),
                    &create_timer,
                    notify,
                )
            },
        );
    }
    // The full-size macOS content view extends beneath the window buttons.
    #[cfg(target_os = "macos")]
    if let Some(strip) = options.layout.as_mut().and_then(|layout| layout.tab_strip.as_mut()) {
        strip.leading_inset = 92;
    }
    let events = platform_desktop::window::WindowLoop::new(create_timer)?;
    browser_app::run(options, platform, events)
}
