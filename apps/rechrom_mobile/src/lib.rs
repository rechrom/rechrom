//! Mobile window layout for a native host with its own event loop.
use browser_shell::layout::{BrowserLayout, NavigationButton::*, NavigationLayout};
pub use browser_shell::{Application, Options, UserEvent};
pub use platform::{host::window::WindowEvent, PlatformServices};

pub const LAYOUT: BrowserLayout = BrowserLayout {
    tab_strip: None,
    navigation: NavigationLayout {
        before_address: &[Back],
        after_address: &[Reload, TabCount, NewTab],
        site_info: false,
        button_size: 44,
        padding: 4,
        button_gap: 0,
        address_gap: 0,
        font_size: 16,
    },
    menu_width: 360,
};

/// Set layout to None if the native host supplies all browser controls.
pub fn options() -> Options {
    Options {
        layout: Some(LAYOUT),
        ..Options::default()
    }
}
