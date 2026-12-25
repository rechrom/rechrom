//! Services and event values shared by embedders. Each window supplies its own
//! clipboard, input sources and dialogs. No OS event types cross this boundary.
use interaction::embedder::{
    drag::{SystemDragRequest, SystemDragSupport},
    editing::{ClipboardHost, EditingBehaviorType, KillRingPlatform},
    event_handler::NativeKeyboardModifiers,
    file_chooser::{FileChooserParams, FileChooserResult},
};
use std::{ffi::CString, io, rc::Rc, sync::Arc};

mod clock;
pub use clock::SceneClock;
pub mod drag;
pub mod output;
pub mod wheel;
pub mod window;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemCursorSize {
    pub width_dip: u32,
    pub height_dip: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InteractionTextSettings {
    pub editing_behavior: EditingBehaviorType,
    pub smart_insert_delete_enabled: bool,
    pub ui_locale: CString,
    pub temporal_locale: Option<interaction::embedder::forms::TemporalInputLocaleData>,
}

/// Returning false retires a cursor observer whose document queue is gone.
/// Dropping the returned subscription stops observation on normal teardown.
pub type CursorChanged = Box<dyn Fn(SystemCursorSize) -> bool + Send>;
#[must_use]
pub struct CursorSubscription(Option<Box<dyn FnOnce()>>);

impl CursorSubscription {
    pub fn new(unsubscribe: impl FnOnce() + 'static) -> Self {
        Self(Some(Box::new(unsubscribe)))
    }
}

impl Drop for CursorSubscription {
    fn drop(&mut self) {
        if let Some(unsubscribe) = self.0.take() {
            unsubscribe();
        }
    }
}

/// The observer and cursor data come from the same device instance.
// Kept: ScreenInfos and keyboard state, impl in platform_desktop.
pub trait InputDeviceProvider: Send + Sync {
    fn cursor_size(&self) -> SystemCursorSize;
    fn subscribe_cursor(
        &self,
        changed: CursorChanged,
        initial: SystemCursorSize,
    ) -> CursorSubscription;
    fn modifiers(&self) -> Result<NativeKeyboardModifiers, &'static str>;
}

// Kept: renderer locale preferences and Intl host zone, impl in platform_desktop.
pub trait LocaleProvider: Send + Sync {
    fn text_settings(&self) -> io::Result<InteractionTextSettings>;
    fn time_zone(&self) -> Option<javascript::quickjs_javascript_runtime::HostTimeZone>;
}

// Kept: FileSystemAccess native file services, impl in platform_desktop.
pub trait FileAccess: Send + Sync {
    fn create_reader(&self) -> io::Result<Arc<dyn fileapi::NativeFileReader>>;
    fn enumerate_folder(&self, path: String, reply: Reply<FileChooserResult>);
}

/// Providers choose the UI sequence or worker on which to start an operation.
/// The reply enqueues its result at most once. Abandoning the operation (also
/// on thread launch failure) reports cancellation to the originating document.
#[must_use]
pub struct Reply<T>(Option<Box<dyn FnOnce(Option<T>) + Send>>);

impl<T> Reply<T> {
    pub fn new(send: impl FnOnce(Option<T>) + Send + 'static) -> Self {
        Self(Some(Box::new(send)))
    }

    pub fn complete(mut self, value: Option<T>) {
        if let Some(send) = self.0.take() {
            send(value);
        }
    }
}

impl<T> Drop for Reply<T> {
    fn drop(&mut self) {
        if let Some(send) = self.0.take() {
            send(None);
        }
    }
}

// Kept: SelectFileDialog, impl in platform_desktop.
pub trait FileChooser: Send + Sync {
    fn choose(&self, params: FileChooserParams, reply: Reply<FileChooserResult>);
}

// Kept: ColorChooser, impl in platform_desktop.
pub trait ColorChooser: Send + Sync {
    fn choose(&self, initial: u32, suggestions: Vec<(u32, String)>, reply: Reply<u32>);
}

pub type DragSupport = dyn Fn(&SystemDragRequest) -> SystemDragSupport + Send + Sync;
pub type ScrollbarTheme = dyn Fn(&mut paint_input_types::layout_input_types::ScrollbarThemeMetrics) + Send + Sync;

pub struct WindowServices {
    pub clipboard: Arc<dyn ClipboardHost + Send + Sync>,
    pub input: Arc<dyn InputDeviceProvider>,
    pub locale: Arc<dyn LocaleProvider>,
    pub files: Arc<dyn FileAccess>,
    pub file_chooser: Option<Arc<dyn FileChooser>>,
    pub color_chooser: Option<Arc<dyn ColorChooser>>,
    pub drag_support: Option<Arc<DragSupport>>,
    pub kill_ring: Arc<dyn Fn() -> Rc<dyn KillRingPlatform> + Send + Sync>,
    pub scrollbar_theme: Arc<ScrollbarTheme>,
}

/// The platform inputs for one page. Capture device and locale values on
/// the window sequence. File readers and editing services are created on
/// the document sequence. No window, clipboard or dialog handle is retained.
#[derive(Clone)]
pub struct PageServices {
    pub text: InteractionTextSettings,
    pub cursor_size: SystemCursorSize,
    pub time_zone: Option<javascript::quickjs_javascript_runtime::HostTimeZone>,
    pub files: Arc<dyn FileAccess>,
    pub kill_ring: Arc<dyn Fn() -> Rc<dyn KillRingPlatform> + Send + Sync>,
    pub scrollbar_theme: Arc<ScrollbarTheme>,
}

impl WindowServices {
    pub fn page_services(&self) -> io::Result<PageServices> {
        Ok(PageServices {
            text: self.locale.text_settings()?,
            cursor_size: self.input.cursor_size(),
            time_zone: self.locale.time_zone(),
            files: self.files.clone(),
            kill_ring: self.kill_ring.clone(),
            scrollbar_theme: self.scrollbar_theme.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn abandoned_operations_cancel_and_completed_operations_reply_once() {
        let (tx, rx) = std::sync::mpsc::channel();
        let reply = |tx: std::sync::mpsc::Sender<Option<u32>>| {
            Reply::new(move |color| tx.send(color).unwrap())
        };
        drop(reply(tx.clone()));
        reply(tx).complete(Some(123));
        assert_eq!(rx.into_iter().collect::<Vec<_>>(), vec![None, Some(123)]);
    }
}
