//! Create one browser application per iOS window scene on the UI sequence.
//! UIKit owns the run loop. Its host supplies the platform services and
//! delivers WindowEvent::Attached with the scene's WindowBinding.
#[cfg(feature = "scroll_probe")]
mod scroll_probe;

use browser_app::{layout::BrowserLayout, Options};
use std::{io, path::PathBuf, sync::Arc};

pub use browser_app::{Application, UserEvent};
pub use platform::{host::window::WindowEvent, PlatformServices};

/// Queue notifications for later delivery as WindowEvent::Message on the
/// main thread. A missing profile directory selects an in-memory profile.
pub fn create_application(
    services: PlatformServices,
    user_data_dir: Option<PathBuf>,
    prefers_reduced_motion: bool,
    notify: Arc<dyn Fn(UserEvent) + Send + Sync>,
) -> io::Result<Application> {
    let mut layout = BrowserLayout::MOBILE;
    // The comparison fixture covers the top row with its readout.
    layout.replace_last_tab = true;
    if !cfg!(feature = "scroll_probe") {
        layout.navigation.at_bottom = true;
        layout.navigation.button_size = 48;
        layout.navigation.padding = 8;
    }
    let options = Options {
        layout: Some(layout),
        // Keep the probe's two viewport scales identical during handoffs.
        touch_zoom: !cfg!(feature = "scroll_probe"),
        user_data_dir,
        prefers_reduced_motion,
        ..Options::default()
    };
    Application::new(options, services, notify)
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
        platform_system::services(),
        |services, profile, notify| {
            let mut app = create_application(services, Some(profile), config.reduce_motion, notify)?;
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
