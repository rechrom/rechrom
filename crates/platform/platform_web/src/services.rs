//! Per-instance window services. No access to host files or the system clipboard.
use interaction::embedder::{
    editing::*, event_handler::NativeKeyboardModifiers, file_chooser::FileChooserResult,
};
use javascript::quickjs_javascript_runtime::HostTimeZone;
use platform::host::*;
use std::{
    ffi::CString,
    io,
    rc::Rc,
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc, Mutex,
    },
};

pub fn window_services(
    devices: Arc<Devices>,
    language: CString,
    zone: String,
) -> Arc<WindowServices> {
    Arc::new(WindowServices {
        clipboard: Arc::new(Pasteboard::default()),
        input: devices,
        locale: Arc::new(Locale { language, zone }),
        files: Arc::new(Files),
        file_chooser: None,
        color_chooser: None,
        drag_support: None,
        kill_ring: Arc::new(|| Rc::new(EmptyRing)),
        scrollbar_theme: Arc::new(|_| {}),
    })
}

#[derive(Default)]
pub struct Devices(pub AtomicU8);
impl InputDeviceProvider for Devices {
    fn cursor_size(&self) -> SystemCursorSize {
        SystemCursorSize {
            width_dip: 0,
            height_dip: 0,
        }
    }
    fn subscribe_cursor(&self, _: CursorChanged, _: SystemCursorSize) -> CursorSubscription {
        CursorSubscription::new(|| {})
    }
    fn modifiers(&self) -> Result<NativeKeyboardModifiers, &'static str> {
        let flags = self.0.load(Ordering::Relaxed);
        Ok(NativeKeyboardModifiers {
            shift: flags & 1 != 0,
            control: flags & 2 != 0,
            option: flags & 4 != 0,
            command: flags & 8 != 0,
            alpha_lock: flags & 16 != 0,
        })
    }
}

struct Locale {
    language: CString,
    zone: String,
}
impl LocaleProvider for Locale {
    fn text_settings(&self) -> io::Result<InteractionTextSettings> {
        Ok(InteractionTextSettings {
            editing_behavior: EditingBehaviorType::Unix,
            smart_insert_delete_enabled: false,
            ui_locale: self.language.clone(),
            temporal_locale: None,
        })
    }
    fn time_zone(&self) -> Option<HostTimeZone> {
        Some(HostTimeZone::Iana(self.zone.clone()))
    }
}

#[derive(Default)]
struct Pasteboard(Mutex<PrimaryClipboardSnapshot>);
impl ClipboardHost for Pasteboard {
    fn ReadPrimarySelection(&self) -> Result<PrimaryClipboardSnapshot, ClipboardHostError> {
        Err(ClipboardHostError::Unavailable)
    }
    fn ReadClipboard(&self) -> Result<PrimaryClipboardSnapshot, ClipboardHostError> {
        Ok(self
            .0
            .lock()
            .map_err(|_| ClipboardHostError::ReadFailed)?
            .clone())
    }
    fn WriteClipboard(&self, value: &PrimaryClipboardSnapshot) -> Result<(), ClipboardHostError> {
        *self.0.lock().map_err(|_| ClipboardHostError::WriteFailed)? = value.clone();
        Ok(())
    }
}
// No native file picker is installed. Never resolve page-supplied paths
// directly against the application's sandbox or its persistent profile.
struct Files;
impl FileAccess for Files {
    fn create_reader(&self) -> io::Result<Arc<dyn fileapi::NativeFileReader>> {
        Ok(Arc::new(Files))
    }
    fn enumerate_folder(&self, _: String, reply: Reply<FileChooserResult>) {
        reply.complete(None);
    }
}
impl fileapi::NativeFileReader for Files {
    fn ContentType(&self, _: &str) -> Result<String, fileapi::NativeFileError> {
        Err(fileapi::NativeFileError::Unavailable)
    }
    fn Read(
        &self,
        _: String,
        _: Option<fileapi::NativeFileMetadata>,
        reply: fileapi::native_file::NativeFileReadCompletion,
    ) {
        reply(Err(fileapi::NativeFileError::Unavailable));
    }
}

// The Web host has no AppKit kill ring (Blink kill_ring.cc).
struct EmptyRing;
impl KillRingPlatform for EmptyRing {
    fn Append(&self, _: &foundation::String) -> Result<(), RequiredKillRingPlatform> {
        Ok(())
    }
    fn Prepend(&self, _: &foundation::String) -> Result<(), RequiredKillRingPlatform> {
        Ok(())
    }
    fn Yank(&self) -> Result<foundation::String, RequiredKillRingPlatform> {
        Ok(foundation::String::new())
    }
    fn StartNewSequence(&self) -> Result<(), RequiredKillRingPlatform> {
        Ok(())
    }
    fn SetToYankedState(&self) -> Result<(), RequiredKillRingPlatform> {
        Ok(())
    }
}
