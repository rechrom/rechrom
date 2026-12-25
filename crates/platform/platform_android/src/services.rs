//! System input, locale and clipboard services for a single Android window.
use super::{Configuration, Handle};
use interaction::embedder::{
    editing::*, event_handler::NativeKeyboardModifiers, file_chooser::FileChooserResult,
};
use javascript::quickjs_javascript_runtime::HostTimeZone;
use platform::{host::*, pointer_device::*, FormFactor, PlatformServices, UserAgentPlatform};
use std::{
    ffi::{c_void, CStr, CString},
    io,
    rc::Rc,
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc,
    },
};

extern "C" {
    fn rc_read(handle: *mut c_void, out: *mut c_void) -> bool;
    fn rc_write(
        handle: *mut c_void,
        text: *const u16,
        len: usize,
        html: *const u16,
        html_len: usize,
    ) -> bool;
    fn rc_display_priority();
}
pub(super) unsafe fn configure(services: &mut PlatformServices, config: &Configuration) {
    services.user_agent = UserAgentPlatform {
        form_factor: if config.tablet {
            FormFactor::Tablet
        } else {
            FormFactor::Mobile
        },
        navigator: if cfg!(target_arch = "aarch64") {
            "Linux armv8l"
        } else {
            "Linux x86_64"
        }
        .into(),
        reduced: "Linux; Android 10; K".into(),
        name: "Android".into(),
        version: CStr::from_ptr(config.version)
            .to_string_lossy()
            .into_owned(),
        architecture: if cfg!(target_arch = "aarch64") {
            "arm"
        } else {
            "x86"
        }
        .into(),
        bitness: "64".into(),
        wow64: false,
    };
    let max_touch_points = config.touch_points;
    services.pointer_devices = Arc::new(move || PointerDevices {
        pointer_types: POINTER_TYPE_COARSE,
        primary_pointer: POINTER_TYPE_COARSE,
        hover_types: HOVER_TYPE_NONE,
        primary_hover: HOVER_TYPE_NONE,
        max_touch_points,
    });
    services.input.use_touch_select_menu = true;
    services.input.scroll.touch_thresholds = Some(platform::TouchScrollThresholds {
        touch_slop: config.touch_slop,
        minimum_fling_velocity: config.min_fling,
        maximum_fling_velocity: config.max_fling,
    });
    services.presentation_thread = Arc::new(|| unsafe { rc_display_priority() });
}
pub(super) unsafe fn window_services(
    config: &Configuration,
    handle: Arc<Handle>,
    devices: Arc<Devices>,
) -> Arc<WindowServices> {
    Arc::new(WindowServices {
        clipboard: Arc::new(Pasteboard { handle }),
        input: devices,
        locale: Arc::new(Locale {
            language: CStr::from_ptr(config.locale).to_owned(),
            zone: CStr::from_ptr(config.zone).to_string_lossy().into_owned(),
        }),
        files: Arc::new(Files),
        file_chooser: None,
        color_chooser: None,
        drag_support: None,
        kill_ring: Arc::new(|| Rc::new(EmptyRing)),
        scrollbar_theme: Arc::new(|_| {}),
    })
}

#[derive(Default)]
pub(super) struct Devices(pub AtomicU8);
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
            editing_behavior: EditingBehaviorType::Android,
            smart_insert_delete_enabled: false,
            ui_locale: self.language.clone(),
            temporal_locale: None,
        })
    }
    fn time_zone(&self) -> Option<HostTimeZone> {
        Some(HostTimeZone::Iana(self.zone.clone()))
    }
}

struct Pasteboard {
    handle: Arc<Handle>,
}
#[no_mangle]
unsafe extern "C" fn rc_android_paste_data(
    out: &mut PrimaryClipboardSnapshot,
    html: bool,
    data: *const u16,
    len: usize,
) {
    if len == 0 {
        return;
    }
    let text = String::from_utf16_lossy(std::slice::from_raw_parts(data, len));
    if html {
        out.html = Some(ClipboardHtml {
            fragment_start: 0,
            fragment_end: text.encode_utf16().count() as u32,
            markup: text,
            source_url: String::new(),
        });
    } else {
        out.plain_text = text;
    }
}
impl ClipboardHost for Pasteboard {
    fn ReadPrimarySelection(&self) -> Result<PrimaryClipboardSnapshot, ClipboardHostError> {
        Err(ClipboardHostError::Unavailable)
    }
    fn ReadClipboard(&self) -> Result<PrimaryClipboardSnapshot, ClipboardHostError> {
        let mut value = PrimaryClipboardSnapshot::default();
        unsafe { rc_read(self.handle.0, std::ptr::from_mut(&mut value).cast()) }
            .then_some(value)
            .ok_or(ClipboardHostError::ReadFailed)
    }
    fn WriteClipboard(&self, value: &PrimaryClipboardSnapshot) -> Result<(), ClipboardHostError> {
        let html = value.html.as_ref().map_or("", |item| item.markup.as_str());
        let text: Vec<_> = value.plain_text.encode_utf16().collect();
        let html: Vec<_> = html.encode_utf16().collect();
        unsafe {
            rc_write(
                self.handle.0,
                text.as_ptr(),
                text.len(),
                html.as_ptr(),
                html.len(),
            )
        }
        .then_some(())
        .ok_or(ClipboardHostError::WriteFailed)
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

// Android has no AppKit kill ring (Blink kill_ring.cc).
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
