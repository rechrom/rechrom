//! UI process services. UIKit owns both pasteboard access and keyboard state.
use super::Configuration;
use interaction::embedder::{
    editing::*, event_handler::NativeKeyboardModifiers, file_chooser::FileChooserResult,
};
use javascript::quickjs_javascript_runtime::HostTimeZone;
use platform::{host::*, pointer_device::*, FormFactor, PlatformServices, UserAgentPlatform};
use std::{
    ffi::{CStr, CString},
    io,
    rc::Rc,
    sync::Arc,
};

extern "C" {
    fn rc_paste_read(out: *mut std::ffi::c_void) -> bool;
    fn rc_paste_write(text: *const u8, len: usize, html: *const u8, html_len: usize) -> bool;
    fn rc_modifiers() -> u8;
    fn rc_set_presentation_priority();
}

pub(super) unsafe fn configure(services: &mut PlatformServices, config: &Configuration) {
    let device = if config.tablet { "iPad" } else { "iPhone" };
    let version = CStr::from_ptr(config.system_version)
        .to_string_lossy()
        .into_owned();
    let os = version.replace('.', "_");
    services.user_agent = UserAgentPlatform {
        form_factor: if config.tablet {
            FormFactor::Tablet
        } else {
            FormFactor::Mobile
        },
        navigator: device.into(),
        reduced: format!(
            "{device}; CPU {}OS {os} like Mac OS X",
            if config.tablet { "" } else { "iPhone " }
        ),
        name: "iOS".into(),
        version,
        architecture: "arm".into(),
        bitness: "64".into(),
        wow64: false,
    };
    services.pointer_devices = Arc::new(|| PointerDevices {
        pointer_types: POINTER_TYPE_COARSE,
        primary_pointer: POINTER_TYPE_COARSE,
        hover_types: HOVER_TYPE_NONE,
        primary_hover: HOVER_TYPE_NONE,
        max_touch_points: 5,
    });
    services.input.keyboard.bindings = platform::KeyBindings::Mac;
    services.input.keyboard.meta_accelerator = true;
    services.input.keyboard.filter_private_function_keys = true;
    services.input.use_touch_select_menu = true;
    services.input.scroll.velocity_from_deliveries = true;
    services.theme.mobile_media_controls = true;
    services.theme.system_ui_alias = Some("BlinkMacSystemFont");
    services.presentation_thread = Arc::new(|| unsafe { rc_set_presentation_priority() });
}

pub(super) unsafe fn window_services(config: &Configuration) -> Arc<WindowServices> {
    Arc::new(WindowServices {
        clipboard: Arc::new(Pasteboard),
        input: Arc::new(Devices),
        locale: Arc::new(Locale {
            language: CStr::from_ptr(config.locale).to_owned(),
            zone: CStr::from_ptr(config.zone).to_string_lossy().into_owned(),
        }),
        files: Arc::new(Files),
        file_chooser: None,
        color_chooser: None,
        drag_support: None,
        kill_ring: Arc::new(|| Rc::new(EmptyRing)),
        scrollbar_theme: Arc::new(|theme| {
            // Keep the painted thumb available while cc fades its layer.
            // Disabling a hidden scrollbar would publish an empty ThumbRect
            // until the next main-thread paint.
            theme.should_disable_invisible_scrollbars = false;
            theme.rounded_overlay_thumb_dip = Some(3);
            // The indicator floats over the page. Preserve author colors.
            for (colors, value) in [(&mut theme.light_colors, 0.), (&mut theme.dark_colors, 1.)] {
                colors.track = Default::default();
                colors.thumb = foundation::PaintColor {
                    red: value, green: value, blue: value, alpha: 0.44,
                };
                colors.thumb_hovered = colors.thumb;
                colors.thumb_pressed = colors.thumb;
            }
        }),
    })
}

struct Devices;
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
        let flags = unsafe { rc_modifiers() };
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
            editing_behavior: EditingBehaviorType::Mac,
            smart_insert_delete_enabled: true,
            ui_locale: self.language.clone(),
            temporal_locale: None,
        })
    }
    fn time_zone(&self) -> Option<HostTimeZone> {
        Some(HostTimeZone::Iana(self.zone.clone()))
    }
}

struct Pasteboard;
#[no_mangle]
unsafe extern "C" fn rc_paste_data(
    out: &mut PrimaryClipboardSnapshot,
    html: bool,
    data: *const u8,
    len: usize,
) {
    if len == 0 {
        return;
    }
    let text = String::from_utf8_lossy(std::slice::from_raw_parts(data, len)).into_owned();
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
        unsafe { rc_paste_read(std::ptr::from_mut(&mut value).cast()) }
            .then_some(value)
            .ok_or(ClipboardHostError::ReadFailed)
    }
    fn WriteClipboard(&self, value: &PrimaryClipboardSnapshot) -> Result<(), ClipboardHostError> {
        let html = value.html.as_ref().map_or("", |item| item.markup.as_str());
        let text = &value.plain_text;
        unsafe { rc_paste_write(text.as_ptr(), text.len(), html.as_ptr(), html.len()) }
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

// AppKit's kill ring is separate from UIPasteboard (Blink kill_ring.cc).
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
