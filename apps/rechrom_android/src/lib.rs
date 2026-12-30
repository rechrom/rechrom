//! One shared browser application per Android activity. The platform owns
//! the Looper, window, IME and display surface.
use browser_app::{layout::BrowserLayout, Application, Options, UserEvent};
use platform::ContextOptions;
use std::{io, path::PathBuf, sync::Arc};

pub fn create_application(
    context_options: ContextOptions,
    user_data_dir: PathBuf,
    notify: Arc<dyn Fn(UserEvent) + Send + Sync>,
) -> io::Result<Application> {
    Application::new(
        Options {
            layout: Some(BrowserLayout::MOBILE),
            touch_zoom: true,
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
