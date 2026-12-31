#![feature(allocator_api)]
//! Web-hosted external event loop. Browser policy lives in the app package.
#![cfg(all(target_arch = "wasm32", target_os = "wasi"))]

pub use skia::src::ports::SkMemory_malloc::skia_net_usable_bytes;

mod clock;
mod script_runtime;
pub use script_runtime::WebScriptRuntimeProvider;
mod fetch;
mod sockets;
pub use sockets::WebSockets;
mod fonts;
pub use fonts::WebFontProvider;
mod images;
pub use images::WebImageProvider;
mod audio;
pub use audio::{WebAudioDecoders, WebAudioDeviceFactory, WebMediaProvider};
mod video;
pub use video::WebVideoDecoderService;
mod intl;
pub use intl::intl;
mod output;
mod services;
mod text_input;
mod touch;
pub use touch::TouchSample;
use text_input::TextInput;
pub use text_input::composition_spans;
pub use fetch::Fetch;
use input_events::*;
use platform::{
    display::{DisplayProvider, ScreenInfo, ScreenRect},
    host::{drag, output::OutputSize, wheel::WheelSample, window::*, SceneClock},
    vsync::{VSyncCallback, VSyncProvider, VSyncTick},
};
use std::{
    cell::{Cell, RefCell},
    ffi::CString,
    rc::Rc,
    sync::{atomic::Ordering, Arc},
    time::{Duration, Instant},
};

#[link(wasm_import_module = "rechrom")]
extern "C" {
    fn wake();
    fn deadline(delay_ms: f64);
    fn title(ptr: *const u8, len: usize);
    fn close_window();
    fn cursor(ptr: *const u8, len: usize);
}

pub fn options(
    http: platform::NetworkTransport,
    cores: usize,
    navigator: &str,
    pointers: platform::pointer_device::PointerDevices,
    maximum_pages: u32,
) -> platform::ContextOptions {
    use platform::{ContextOptions, UserAgentPlatform};
    ContextOptions {
        http,
        memory: Arc::new(move || platform::memory::MemoryInfo {
            linear_bytes: Some(core::arch::wasm32::memory_size(0) as u64 * 65536),
            limit_bytes: (maximum_pages != 0).then_some(u64::from(maximum_pages) * 65536),
            ..Default::default()
        }),
        // DOM WheelEvent exposes deltas but no explicit begin/end phases.
        // Use Blink's velocity idle interval (elastic_overscroll_controller.cc:49)
        // to release the gesture on the browser sequence.
        input: platform::InputPreferences {
            scroll: platform::ScrollPreferences {
                wheel_gesture_timeout: Some(Duration::from_millis(100)),
                ..Default::default()
            },
            ..Default::default()
        },
        // Blink platform/widget/compositing/layer_tree_settings.cc:330-338.
        // The canvas displays cc's translated root and nested scroll layers.
        compositor: platform::CompositorPreferences {
            elastic_overscroll_supported: true,
            elastic_overscroll_on_root: true,
            ..Default::default()
        },
        fonts: platform::font::Fonts::new(WebFontProvider),
        pointer_devices: Arc::new(move || pointers),
        available_parallelism: std::num::NonZeroUsize::new(cores),
        user_agent: UserAgentPlatform {
            navigator: navigator.to_owned(),
            reduced: "WebAssembly".into(),
            name: "Web".into(),
            architecture: "wasm".into(),
            bitness: usize::BITS.to_string(),
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn notify() {
    unsafe { wake() }
}
struct Monitor(Rc<Cell<OutputSize>>);
impl DisplayProvider for Monitor {
    fn screen_info(&self) -> Option<ScreenInfo> {
        let s = self.0.get();
        Some(ScreenInfo::new(
            ScreenRect::new(
                0,
                0,
                (s.width as f64 / s.scale).round() as i32,
                (s.height as f64 / s.scale).round() as i32,
            ),
            s.scale,
        ))
    }
}
struct FrameSource;
impl VSyncProvider for FrameSource {
    // Like CVDisplayLink, rAF supplies the current pulse even while idle.
    // ExternalBeginFrameSource gates delivery and handles renewed demand
    // (components/viz/service/frame_sinks/external_begin_frame_source_mac.cc:396-428).
    fn request_vsync(&self) {}
}

pub struct CanvasWindow {
    output: output::Canvas,
    text_input: TextInput,
    contacts: touch::Contacts,
    size: Rc<Cell<OutputSize>>,
    controls: Rc<WindowControls>,
    devices: Arc<services::Devices>,
    clock: SceneClock,
    callback: Rc<RefCell<Option<VSyncCallback>>>,
}
impl CanvasWindow {
    pub fn new(width: u32, height: u32, scale: f64) -> Self {
        Self::new_in(width, height, scale, Default::default())
    }

    pub fn new_in(width: u32, height: u32, scale: f64, allocator: memory_allocator::MemoryAllocator) -> Self {
        Self {
            output: output::Canvas::new(allocator),
            text_input: TextInput::default(),
            contacts: touch::Contacts::default(),
            size: Rc::new(Cell::new(OutputSize {
                width,
                height,
                scale,
            })),
            devices: Arc::default(),
            controls: Rc::default(),
            clock: SceneClock::default(),
            callback: Rc::default(),
        }
    }
    pub fn binding(&self, language: CString, zone: String) -> WindowBinding {
        let callback = self.callback.clone();
        WindowBinding {
            metrics: self.metrics(),
            display: Box::new(Monitor(self.size.clone())),
            text_input: Box::new(self.text_input.clone()),
            controls: self.controls.clone(),
            services: services::window_services(self.devices.clone(), language, zone),
            output: Box::new(self.output.clone()),
            connect_vsync: Box::new(move |_, notify| {
                callback.replace(Some(notify));
                Ok(Box::new(FrameSource))
            }),
        }
    }
    pub fn presented(&self, id: u32, shown: bool) {
        self.output.presented(id, shown);
    }
    pub fn tick(&self, t: f64, interval: f64) {
        if let Some(cb) = self.callback.borrow().as_ref() {
            cb(VSyncTick {
                timestamp: self.clock.at_with_clock(t, clock::now_seconds),
                interval: Duration::from_secs_f64(interval),
                display_time: None,
                animation_tick: true,
                timer_fallback: false,
            })
        }
    }
    pub fn arm_deadline(&self) {
        unsafe {
            deadline(self.controls.deadline().map_or(-1., |d| {
                d.saturating_duration_since(Instant::now()).as_secs_f64() * 1000.
            }))
        }
    }
    pub fn resize(&self, width: u32, height: u32, scale: f64) -> WindowMetrics {
        self.size.set(OutputSize {
            width,
            height,
            scale,
        });
        self.metrics()
    }
    pub fn metrics(&self) -> WindowMetrics {
        WindowMetrics {
            pixels: self.size.get(),
            origin_dip: Some((0, 0)),
            content_safe_area: None,
        }
    }
    fn modifiers(&self, flags: u8) -> EventModifiers {
        self.devices.0.store(flags, Ordering::Relaxed);
        EventModifiers {
            shift: flags & 1 != 0,
            control: flags & 2 != 0,
            alt: flags & 4 != 0,
            meta: flags & 8 != 0,
        }
    }
    pub fn mouse<T>(
        &self,
        kind: u32,
        x: f64,
        y: f64,
        button: i32,
        buttons: u16,
        count: i32,
        flags: u8,
        screen_x: f64,
        screen_y: f64,
        time: f64,
    ) -> WindowEvent<T> {
        let r#type = match kind {
            1 => MouseEventType::kDown,
            2 => MouseEventType::kUp,
            3 => MouseEventType::kEnter,
            4 => MouseEventType::kLeave,
            _ => MouseEventType::kMove,
        };
        let button = match button {
            0 => MouseButton::kPrimary,
            1 => MouseButton::kMiddle,
            2 => MouseButton::kSecondary,
            _ => MouseButton::kNone,
        };
        WindowEvent::Input(InputEvent::Mouse(MouseEvent {
            r#type,
            button,
            buttons,
            click_count: count,
            position: Offset { x, y },
            screen_position: Some(Offset { x: screen_x, y: screen_y }),
            timestamp: Some(self.clock.at_with_clock(time, clock::now_seconds)),
            modifiers: self.modifiers(flags),
            target_node_id: None,
        }))
    }
    pub fn wheel<T>(
        &self,
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
        precise: bool,
        flags: u8,
        time: f64,
        momentum: bool,
    ) -> WindowEvent<T> {
        let scale = self.size.get().scale;
        let unit = if precise { scale } else { 1. };
        WindowEvent::Wheel(WheelSample {
            position: Offset { x, y },
            delta: Offset {
                x: -dx * unit,
                y: -dy * unit,
            },
            precise,
            scale,
            phase: WheelPhase::kNone,
            // Blink core/events/wheel_event.cc:115,130. The optional momentum
            // bit identifies an inertial update, not the start/end of a fling.
            native: momentum.then_some(WheelMetadata {
                timestamp_seconds: time,
                phase: 0,
                momentum_phase: WheelPhase::kChanged.ToWebPhase().0.into(),
            }),
            // Match touch and VSync on the same scene clock across workers.
            observed_at: self.clock.at_with_clock(time, clock::now_seconds),
            modifiers: self.modifiers(flags),
        })
    }
    pub fn key<T>(
        &self,
        down: bool,
        key: String,
        code: String,
        key_code: u32,
        location: u32,
        flags: u8,
        repeat: bool,
    ) -> WindowEvent<T> {
        let modifiers = self.modifiers(flags);
        let character = (down && !modifiers.control && !modifiers.meta)
            .then(|| match key.as_str() {
                "Enter" => Some("\r".into()),
                _ if key.chars().count() == 1 => Some(key.clone()),
                _ => None,
            })
            .flatten();
        WindowEvent::Keyboard(KeyboardInput {
            key: KeyEvent {
                key,
                code,
                key_code,
                location,
                modifiers,
                repeat,
                r#type: if down {
                    KeyEventType::kDown
                } else {
                    KeyEventType::kUp
                },
                timestamp: Some(Instant::now()),
                is_confirmed_physical_keyboard_input: true,
                unmodified_text: character.clone().unwrap_or_default(),
                ..Default::default()
            },
            character,
        })
    }
}
impl PlatformWindow for CanvasWindow {
    fn exit(&self) {
        unsafe { close_window() }
    }
    fn set_title(&self, s: &str) {
        unsafe { title(s.as_ptr(), s.len()) }
    }
    fn set_cursor(&self, value: &Cursor) {
        let s = format!("{value:?}");
        unsafe { cursor(s.as_ptr(), s.len()) }
    }
    fn start_drag(&self, _: drag::Start) {} // No drag_support advertised.
}
