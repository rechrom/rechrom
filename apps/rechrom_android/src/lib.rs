//! One shared browser application per Android activity. The platform owns
//! the Looper, window, IME and display surface.
use browser_app::{layout::BrowserLayout, Application, Options, UserEvent};
use platform::ContextOptions;
use std::{io, path::PathBuf, sync::Arc};

// Only the standalone native product opts in. Library consumers keep
// control of the final binary's allocation entry point.
#[cfg(feature = "global_heap_stats")]
#[global_allocator]
pub static HEAP: memory_allocator::GlobalHeap<std::alloc::System> =
    memory_allocator::GlobalHeap::new(std::alloc::System);

pub fn create_application(
    context_options: ContextOptions,
    user_data_dir: PathBuf,
    notify: Arc<dyn Fn(UserEvent) + Send + Sync>,
) -> io::Result<Application> {
    create_application_with_allocator(
        context_options,
        user_data_dir,
        notify,
        browser_app::MemoryAllocator::new("Browser"),
    )
}

/// Supply a private allocator or one child of a host-owned group per window.
pub fn create_application_with_allocator(
    context_options: ContextOptions,
    user_data_dir: PathBuf,
    notify: Arc<dyn Fn(UserEvent) + Send + Sync>,
    memory_allocator: browser_app::MemoryAllocator,
) -> io::Result<Application> {
    Application::new(
        Options {
            memory_allocator,
            layout: Some(BrowserLayout::MOBILE),
            viewport_enabled: true,
            viewport_meta_enabled: true,
            user_data_dir: Some(user_data_dir),
            ..Options::default()
        },
        context_options,
        notify,
    )
}

/// # Safety
/// Called once from the view on its UI thread. The platform takes ownership
/// of the JNI handle, including on failure, and borrows the configuration.
#[cfg(target_os = "android")]
#[no_mangle]
unsafe extern "C" fn rc_android_create(
    handle: *mut std::ffi::c_void,
    config: &platform_android::Configuration,
) -> *mut platform_android::Scene {
    platform_android::attach(
        handle,
        config,
        platform_system::options(),
        |context_options, profile, notify| {
            let mut app = create_application(context_options, profile, notify)?;
            Ok(
                move |window: &dyn platform::host::window::PlatformWindow, event| {
                    app.handle_event(window, event)
                },
            )
        },
    )
    .unwrap_or_else(|error| {
        platform_android::report_error(&error);
        std::ptr::null_mut()
    })
}
