//! Create one browser application per iOS window scene on the UI sequence.
//! UIKit owns the run loop. Its host supplies the platform services and
//! delivers WindowEvent::Attached with the scene's WindowBinding.
use browser_shell::{layout::BrowserLayout, Options};
use std::{io, path::PathBuf, sync::Arc};

pub use browser_shell::{Application, UserEvent};
pub use platform::{host::window::WindowEvent, PlatformServices};

/// Queue notifications for later delivery as WindowEvent::Message on the
/// main thread. A missing profile directory selects an in-memory profile.
pub fn create_application(
    services: PlatformServices,
    user_data_dir: Option<PathBuf>,
    notify: Arc<dyn Fn(UserEvent) + Send + Sync>,
) -> io::Result<Application> {
    let options = Options {
        layout: Some(BrowserLayout::MOBILE),
        user_data_dir,
        ..Options::default()
    };
    Application::new(options, services, notify)
}
