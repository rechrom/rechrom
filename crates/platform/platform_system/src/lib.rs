#![allow(non_snake_case)]

//! OS services for the embedding (AGENTS.md 1.5). The host selects a VSync
//! provider per display and sets presentation worker priority. Engines get
//! typed font, system color and pointer information from the embedding.

pub mod font_catalog;
#[cfg(any(target_vendor = "apple", all(test, unix)))]
mod mapped_font;
mod memory;
pub mod native_system_colors;
pub mod pointer_device;
pub mod system_font_provider;
pub mod thread_priority;
pub mod vsync;

use std::sync::Arc;

/// Default services for an independent Page or a desktop host. No event loop
/// is created. Embedders can replace individual factories before assembly.
pub fn options() -> platform::ContextOptions {
    platform::ContextOptions {
        memory: Arc::new(memory::sample),
        http: platform::NetworkTransport::pooled(Arc::new(platform_http::Sockets)),
        fonts: platform::font::Fonts::new(NativeFontProvider),
        input: input_preferences(),
        // Blink web_preferences.h:325-331. Choose the host default before
        // handing the preferences to the platform-independent Page.
        desktop_maximum_page_scale: if cfg!(target_os = "macos") { 3.0 } else { 4.0 },
        theme: renderer_theme(),
        compositor: compositor_preferences(),
        user_agent: Default::default(),
        execution_context: platform::ExecutionContextPreferences {
            // line_ending.cc, zlib/zutil.h (OS_CODE), gpu.cc:399-411.
            native_crlf: cfg!(windows),
            gzip_os_code: if cfg!(windows) { 10 } else if cfg!(target_vendor = "apple") { 19 } else { 3 },
            prefer_rgba8_canvas: cfg!(any(target_os = "android", target_os = "linux")),
        },
        media: platform::MediaServices {
            #[cfg(target_os = "macos")]
            first_frame: Some(Arc::new(platform_macos::video_frame_decoder::decode)),
            ..Default::default()
        },
        pointer_devices: Arc::new(pointer_device::current),
        system_colors: Arc::new(native_system_colors::GetCurrentSysColors),
        available_parallelism: std::thread::available_parallelism().ok(),
        presentation_thread: Arc::new(thread_priority::set_presentation_thread_priority),
        #[cfg(target_os = "macos")]
        create_timer: Arc::new(|| Ok(Arc::new(platform_macos::timer_queue::TimerQueue::new()?))),
        #[cfg(not(target_os = "macos"))]
        create_timer: platform::portable_timer_provider(),
    }
}

/// Shared native embedding. OS matching and strike selection stay with the
/// existing target-specific implementations in system_font_provider and Skia.
pub struct NativeFontProvider;

impl platform::font::FontProvider for NativeFontProvider {
    fn create_services(&self) -> platform::font::FontServices {
        font_services()
    }
}

pub fn font_services() -> platform::font::FontServices {
    let render = system_font_provider::PlatformFontRenderSettings();
    platform::font::FontServices {
        decoded_allocator: Default::default(),
        engines: font_engine::embedder::FontComponents {
            #[cfg(any(target_vendor = "apple", windows))]
            raster: Some(Arc::new(raster::SkiaFontBackendFactory::new(render))),
            ..Default::default()
        },
        web_fonts: Some(Arc::new(web_font::WebFontEngine)),
        create_from_data: None,
        create_provider: Arc::new(|| {
            Box::new(system_font_provider::BrowserSystemFontProvider::default())
        }),
        settings: system_font_provider::PlatformSystemFontSettings().clone(),
        render,
    }
}

/// WebPreferences defaults and native input conventions. These remain
/// independent of the document's current editing behavior and UI locale.
fn input_preferences() -> platform::InputPreferences {
    let mut input = platform::InputPreferences::default();
    // runtime_enabled_features.json5 and the PagePopup dependency gate.
    input.page_popup_copy_paste = !cfg!(any(target_os = "android", target_os = "ios"));
    // ui/base/ui_base_features.cc:276-284 and chrome_content_browser_client.cc:4893-4899.
    input.touch_drag_drop_enabled = cfg!(any(
        target_os = "android", target_os = "linux", target_os = "windows",
    ));
    input.touch_drag_end_context_menu = cfg!(any(target_os = "linux", target_os = "windows"));
    input.scroll.handle_wheel_modifiers = cfg!(any(
        target_os = "windows",
        target_os = "linux",
        target_os = "fuchsia",
        target_os = "android"
    ));
    if cfg!(target_os = "windows") {
        input.keyboard.bindings = platform::KeyBindings::Windows;
        input.touch_drag_on_short_press = true;
        input.drag.selection_crlf = true;
        input.select_trailing_whitespace = true;
        input.context_menu_on_mouse_up = true;
        input.menu_key_on_key_up = true;
        input.pen_drag_enabled = false;
    } else if cfg!(target_os = "macos") {
        input.keyboard = platform::KeyboardPreferences {
            bindings: platform::KeyBindings::Mac,
            meta_accelerator: true,
            control_alt_access_keys: true,
            allow_alt_tab: true,
            filter_private_function_keys: true,
            reserve_control_home_end: true,
            smart_replace_character_sets: true,
            read_native_modifiers: true,
            ..Default::default()
        };
        input.drag.max_image_size_dip = 400;
        input.drag.copy_with_alt = true;
        input.scroll.native_shift_wheel = true;
        input.scroll.page_overlap_limit = Some(40);
        input.use_system_repeat_timing = true;
        input.open_select_with_arrows = true;
        input.artificial_pointer_event_fallback = true;
        input.control_click_context_menu = true;
        input.shift_f10_context_menu = false;
        input.fade_scrollbar_on_wheel_may_begin = true;
        input.drag_threshold = 3;
        input.text_drag_delay = std::time::Duration::from_millis(150);
    } else if cfg!(target_os = "linux") {
        input.keyboard.bindings = platform::KeyBindings::Linux;
        input.scroll.center_on_middle_click = true;
        input.scroll.disable_thumb_snap_back = true;
    } else if cfg!(target_os = "android") {
        input.keyboard.bindings = platform::KeyBindings::Android;
        input.keyboard.control_alt_document_scroll = true;
        input.keyboard.native_process_key = true;
        input.keyboard.touch_password_echo = true;
        input.use_touch_select_menu = true;
        input.left_click_to_handle_suggestion = true;
        input.text_fragment_tap_opens_context_menu = true;
    }
    input
}

fn compositor_preferences() -> platform::CompositorPreferences {
    let elastic_overscroll_supported = cfg!(any(target_vendor = "apple", target_os = "android"));
    platform::CompositorPreferences {
        browser_controls: if cfg!(target_os = "android") {
            platform::BrowserControlsMode::OffsetTags
        } else if cfg!(target_os = "ios") {
            platform::BrowserControlsMode::TopAndBottom
        } else {
            platform::BrowserControlsMode::Top
        },
        short_scroll_animations: cfg!(target_os = "android"),
        bgra_output: cfg!(target_vendor = "apple"),
        // Both mobile hosts translate the viewport for direct manipulation.
        // The impl input owner selects rubber-banding by input device.
        stretch_overscroll: false,
        xr_hit_testing: cfg!(target_os = "android"),
        opaque_solid_color_layers_only: cfg!(target_os = "macos"),
        uniform_corner_radii_only: cfg!(target_os = "macos"),
        elastic_overscroll_supported,
        elastic_overscroll_on_root: elastic_overscroll_supported,
        high_dpi_tile_size: cfg!(target_vendor = "apple").then_some(512),
        painted_overlay_scrollbars: cfg!(target_vendor = "apple"),
        fluent_scrollbars: cfg!(any(target_os = "windows", target_os = "linux")),
        raster_inducing_scroll: cfg!(any(target_os = "windows", target_os = "linux")),
        android_frame_throttling: cfg!(target_os = "android"),
    }
}

// renderer_preferences_util.cc:118-119, layout_theme_mac.mm:83-93,
// layout_theme_ios.mm:40-50, media_controls_resource_loader.cc:83-101.
fn renderer_theme() -> platform::RendererTheme {
    let mut theme = platform::RendererTheme::default();
    if cfg!(target_vendor = "apple") {
        theme.text = platform::TextTheme {
            selection_foreground: None,
            spelling: 0xbfff_3b30,
            grammar: 0xbf19_af32,
            markers: platform::MarkerStyle::Dotted,
        };
    }
    if cfg!(target_os = "macos") {
        theme.focus_ring = 0xff00_5fcc;
        theme.system_ui_alias = Some("BlinkMacSystemFont");
    }
    if cfg!(target_os = "android") {
        theme.mobile_media_controls = true;
        if foundation::blink_features::AndroidSpellcheckNativeUiEnabled() {
            theme.text.markers = platform::MarkerStyle::NativeSpellcheck;
        }
    }
    theme
}
