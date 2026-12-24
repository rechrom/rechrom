//! Desktop implementations of the browser host services. This crate owns
//! OS handles and native callbacks. Browser UI and routing live in the host.
#![allow(non_snake_case)]
mod color_chooser;
pub mod cursor_screen_info;
pub mod devtools_window;
mod file_chooser;
pub mod high_resolution_timer;
mod host_time_zone;
mod input;
pub mod interaction_text_settings;
pub mod memory;
pub mod native_crash_report;
mod native_drag;
mod native_file;
mod native_keyboard_modifiers;
mod native_kill_ring;
mod native_mime;
mod primary_clipboard;
pub mod sampling;
pub mod scrollbar_theme_settings;
pub mod system_info;
mod temporal_input_locale;
mod text_input;
pub mod window;
mod window_surface;
mod display;

use platform::host::{self, WindowServices};
use std::{rc::Rc, sync::Arc};

/// Only expose real devices. The Page's null device remains the default.
pub fn audio_output() -> Option<Arc<dyn webaudio::platform::AudioDeviceFactory>> {
    #[cfg(windows)]
    return Some(Arc::new(
        platform_windows::audio_output::WasapiAudioDeviceFactory,
    ));
    #[cfg(not(windows))]
    None
}

pub fn video_decoders() -> Option<Arc<dyn media::video_decoder::VideoDecoderService>> {
    #[cfg(windows)]
    return Some(Arc::new(
        platform_windows::video_decoder::MediaFoundationVideoDecoderService::default(),
    ));
    #[cfg(not(windows))]
    None
}

/// Bind clipboard ownership to the native window, independently of the
/// renderer's current target. Headless never acquires a desktop clipboard.
pub fn headless_services() -> Arc<WindowServices> {
    window_services(None)
}

fn window_services(window: Option<Arc<winit::window::Window>>) -> Arc<WindowServices> {
    let native = window.is_some();
    Arc::new(WindowServices {
        clipboard: window.map_or_else(
            primary_clipboard::PrimaryClipboard::headless,
            primary_clipboard::PrimaryClipboard::for_window,
        ),
        input: Arc::new(DesktopInput),
        locale: Arc::new(DesktopLocale),
        files: Arc::new(DesktopFiles),
        file_chooser: native.then(|| Arc::new(DesktopFiles) as Arc<dyn host::FileChooser>),
        color_chooser: native.then(|| Arc::new(DesktopColorChooser) as Arc<dyn host::ColorChooser>),
        drag_support: if native {
            Some(Arc::new(|request| native_drag::support(true, request)))
        } else {
            None
        },
        kill_ring: Arc::new(|| Rc::new(native_kill_ring::NativeKillRing)),
        scrollbar_theme: Arc::new(scrollbar_theme_settings::configure_platform_scrollbar_theme),
    })
}

struct DesktopInput;

impl host::InputDeviceProvider for DesktopInput {
    fn cursor_size(&self) -> host::SystemCursorSize {
        cursor_screen_info::current()
    }

    fn subscribe_cursor(
        &self,
        changed: host::CursorChanged,
        initial: host::SystemCursorSize,
    ) -> host::CursorSubscription {
        cursor_screen_info::subscribe(changed, initial)
    }

    fn modifiers(
        &self,
    ) -> Result<interaction::embedder::event_handler::NativeKeyboardModifiers, &'static str> {
        native_keyboard_modifiers::current()
    }
}

struct DesktopLocale;

impl host::LocaleProvider for DesktopLocale {
    fn text_settings(&self) -> std::io::Result<host::InteractionTextSettings> {
        interaction_text_settings::current()
    }

    fn time_zone(&self) -> Option<javascript::quickjs_javascript_runtime::HostTimeZone> {
        host_time_zone::current()
    }
}

use interaction::embedder::file_chooser::{FileChooserParams, FileChooserResult};

struct DesktopFiles;

impl host::FileAccess for DesktopFiles {
    fn create_reader(&self) -> std::io::Result<Arc<dyn fileapi::NativeFileReader>> {
        native_file::create()
    }

    fn enumerate_folder(&self, path: String, reply: host::Reply<FileChooserResult>) {
        let _ = std::thread::Builder::new()
            .name("file-chooser-enumeration".into())
            .spawn(move || reply.complete(file_chooser::enumerate_folder(&path)));
    }
}

impl host::FileChooser for DesktopFiles {
    fn choose(&self, params: FileChooserParams, reply: host::Reply<FileChooserResult>) {
        let _ = std::thread::Builder::new()
            .name("file-chooser".into())
            .spawn(move || reply.complete(file_chooser::show_dialog(&params)));
    }
}

struct DesktopColorChooser;

impl host::ColorChooser for DesktopColorChooser {
    fn choose(&self, initial: u32, suggestions: Vec<(u32, String)>, reply: host::Reply<u32>) {
        let _ = std::thread::Builder::new()
            .name("color-chooser".into())
            .spawn(move || reply.complete(color_chooser::choose_color(initial, &suggestions)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use interaction::embedder::editing::PrimaryClipboardSnapshot;

    #[test]
    fn headless_services_share_only_the_non_backed_clipboard() {
        let first = headless_services();
        let second = headless_services();
        assert!(
            first.file_chooser.is_none()
                && first.color_chooser.is_none()
                && first.drag_support.is_none()
        );
        assert!(Arc::ptr_eq(&first.clipboard, &second.clipboard));
        let original = first.clipboard.ReadClipboard().unwrap();
        let mut value = PrimaryClipboardSnapshot::default();
        value.plain_text = "headless clipboard".into();
        first.clipboard.WriteClipboard(&value).unwrap();
        let read_back = second.clipboard.ReadClipboard().unwrap();
        first.clipboard.WriteClipboard(&original).unwrap();
        assert_eq!(read_back.plain_text, value.plain_text);
    }
}
