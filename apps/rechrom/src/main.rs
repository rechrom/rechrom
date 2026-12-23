// Chromium identifiers keep their source spelling.
#![allow(non_snake_case)]

// Diagnostic builds alone replace Rust's global allocation entry point. The
// ordinary Release build retains the standard allocator without header overhead.
#[cfg(feature = "allocation_diagnostics")]
#[global_allocator]
static ALLOCATOR: browser_tracing::allocation::PhaseAllocator =
    browser_tracing::allocation::PhaseAllocator;

mod app;
mod audio_output;
mod begin_frame_source;
mod browser_host;
mod chrome;
mod color_chooser;
mod crash_report;
mod cursor_screen_info;
mod devtools_drag;
mod devtools_host;
mod devtools_window;
mod display;
mod engine;
mod favicon;
mod file_chooser;
mod headless;
mod high_resolution_timer;
mod host_time_zone;
mod input;
mod input_surface_routing;
mod interaction_text_settings;
mod memory_diagnostics;
mod native_crash_report;
mod native_drag;
mod native_keyboard_modifiers;
mod native_kill_ring;
mod navigation;
mod options;
mod page_dom;
mod page_error;
mod page_presentation;
mod page_runtime;
mod presentation_runtime;
mod profile;
mod sampling_profiler;
mod primary_clipboard;
mod screencast;
mod scrollbar_theme_settings;
mod tabs;
mod temporal_input_locale;
mod user_agent_metadata;
mod video_decoder;
mod window_runtime;
mod worker_threads;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    native_crash_report::install();
    let _high_resolution_timer = high_resolution_timer::HighResolutionTimer::activate();
    // BrowserMainLoop::PreEarlyInitialization sets the UI thread's default
    // type to kPresentation (content/browser/browser_main_loop.cc:579). This
    // thread receives native resize/input before the frame threads it feeds.
    engine::set_presentation_thread_priority();
    interaction_text_settings::initialize()?;
    scrollbar_theme_settings::initialize()?;
    memory_diagnostics::start_sampler();
    let Some(options) = options::Options::parse()? else {
        return Ok(());
    };
    profile::InitializeStorage(&options);
    // The audio output Web Audio's AudioContexts open (headless keeps the
    // null device).
    audio_output::initialize(&options);
    // The platform video decoders a `<video>` element's player selects
    // first (Media Foundation on Windows, headless runs included).
    video_decoder::initialize();
    let result = app::run(options);
    profile::ShutdownStorage();
    result
}

mod window_surface;

mod native_file;
mod native_mime;
