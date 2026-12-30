//! Create one browser application per iOS window scene on the UI sequence.
//! UIKit owns the run loop. Its host supplies the platform services and
//! delivers WindowEvent::Attached with the scene's WindowBinding.
#[cfg(feature = "scroll_probe")]
mod scroll_probe;

use browser_app::{layout::BrowserLayout, Options};
use std::{io, path::PathBuf, sync::Arc};

// Only the standalone native product opts in. Library consumers keep
// control of the final binary's allocation entry point.
#[cfg(feature = "global_heap_stats")]
#[global_allocator]
pub static HEAP: memory_allocator::GlobalHeap<std::alloc::System> =
    memory_allocator::GlobalHeap::new(std::alloc::System);

pub use browser_app::{Application, UserEvent};
pub use platform::{host::window::WindowEvent, ContextOptions};

/// Queue notifications for later delivery as WindowEvent::Message on the
/// main thread. A missing profile directory selects an in-memory profile.
pub fn create_application(
    context_options: ContextOptions,
    user_data_dir: Option<PathBuf>,
    prefers_reduced_motion: bool,
    notify: Arc<dyn Fn(UserEvent) + Send + Sync>,
) -> io::Result<Application> {
    create_application_with_allocator(
        context_options,
        user_data_dir,
        prefers_reduced_motion,
        notify,
        browser_app::MemoryAllocator::new("Browser"),
    )
}

/// Supply a private allocator or one child of a host-owned group per window.
pub fn create_application_with_allocator(
    context_options: ContextOptions,
    user_data_dir: Option<PathBuf>,
    prefers_reduced_motion: bool,
    notify: Arc<dyn Fn(UserEvent) + Send + Sync>,
    memory_allocator: browser_app::MemoryAllocator,
) -> io::Result<Application> {
    #[cfg(feature = "scroll_probe")]
    let layout = scroll_probe::LAYOUT;
    #[cfg(not(feature = "scroll_probe"))]
    let layout = BrowserLayout::MOBILE;
    let options = Options {
        memory_allocator,
        // Closing the last tab must keep the iOS scene alive.
        layout: Some(BrowserLayout {
            replace_last_tab: true,
            ..layout
        }),
        // Keep the probe's two viewport scales identical during handoffs.
        touch_zoom: !cfg!(feature = "scroll_probe"),
        viewport_enabled: !cfg!(feature = "scroll_probe"),
        viewport_meta_enabled: !cfg!(feature = "scroll_probe"),
        user_data_dir,
        prefers_reduced_motion,
        ..Options::default()
    };
    Application::new(options, context_options, notify)
}

// The native target links the Cargo static library and calls this factory
// once per connected UIWindowScene. All UIKit operations stay in platform_ios.
#[cfg(target_os = "ios")]
#[no_mangle]
unsafe extern "C" fn rechrom_create(
    view: *mut std::ffi::c_void,
    config: &platform_ios::Configuration,
) -> *mut platform_ios::Scene {
    let result = platform_ios::attach(
        view,
        config,
        platform_system::options(),
        |context_options, profile, notify| {
            let mut app = create_application(context_options, Some(profile), config.reduce_motion, notify)?;
            Ok(
                move |window: &dyn platform::host::window::PlatformWindow, event| {
                    app.handle_event(window, event)
                },
            )
        },
    );
    result.unwrap_or_else(|error| {
        eprintln!("Unable to start Rechrom: {error}");
        std::ptr::null_mut()
    })
}
