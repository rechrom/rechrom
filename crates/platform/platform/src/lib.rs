#![feature(allocator_api)]
//! Values and contracts shared by system providers and embedders.
//! Native window libraries and concrete system providers stay above this crate.
#![allow(non_snake_case)]

pub mod display;
pub mod font;
pub mod host;
pub mod memory;
pub mod pointer_device;
pub mod text_input;
pub mod vsync;

pub use interaction::embedder::{
    DragPreferences, InputPreferences, KeyBindings, KeyboardPreferences, ScrollPreferences,
};
pub use style_values::{MarkerStyle, RendererTheme, TextTheme};
pub use compositor_values::compositor_config::{BrowserControlsMode, CompositorPreferences};
use std::sync::Arc;

/// Process metadata for diagnostics. WASI has no PID and std::process::id panics there.
pub fn process_id() -> Option<u32> {
    #[cfg(target_arch = "wasm32")]
    { None }
    #[cfg(not(target_arch = "wasm32"))]
    { Some(std::process::id()) }
}

/// Optional native services, independent of the profile's playback policy.
#[derive(Clone, Default)]
pub struct MediaServices {
    pub audio: Option<Arc<dyn webaudio::platform::AudioDeviceFactory>>,
    pub video: Option<Arc<dyn media::video_decoder::VideoDecoderService>>,
    pub first_frame: Option<Arc<image_resource::VideoFrameDecoder>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FormFactor {
    #[default]
    Desktop,
    Mobile,
    Tablet,
}

/// Platform facts for an embedder's reduced User-Agent and client hints.
/// The product supplies its own brand, version and headless policy.
#[derive(Clone, Debug, Default)]
pub struct UserAgentPlatform {
    pub form_factor: FormFactor,
    /// NavigatorID::platform is independent of the frozen UA token.
    pub navigator: String,
    pub reduced: String,
    pub name: String,
    pub version: String,
    pub architecture: String,
    pub bitness: String,
    pub wow64: bool,
}

pub use executor::DeadlineTimer;
pub use loader::network::{websocket, HTTPTransport, NetworkTransport, URLWakeCallback, WebSocketTransport};
pub use webapi_bindings::ExecutionContextPreferences;
/// Each call creates an independent wake source for one waiting sequence.
pub type TimerProvider = Arc<dyn Fn() -> std::io::Result<Arc<dyn DeadlineTimer>> + Send + Sync>;

pub fn portable_timer_provider() -> TimerProvider {
    Arc::new(|| Ok(Arc::new(executor::PortableTimer::default())))
}

/// WASI pthread stacks occupy allocator blocks in the module's linear memory.
/// This is a property of the execution target, independent of the window host.
pub const THREAD_STACKS_IN_LINEAR_MEMORY: bool = cfg!(target_arch = "wasm32");

pub type ThreadInitializer = Arc<dyn Fn() + Send + Sync>;

/// Supplied by the embedder at context creation. No window, Page or native
/// handle lives here. Each consumer receives just the services it needs.
#[derive(Clone)]
pub struct ContextOptions {
    pub memory: memory::MemoryProvider,
    pub http: NetworkTransport,
    pub fonts: font::Fonts,
    pub input: InputPreferences,
    /// WebPreferences desktop pinch limit (web_preferences.h:320-331).
    /// Page applies the mobile viewport constraints separately.
    pub desktop_maximum_page_scale: f32,
    pub theme: RendererTheme,
    pub compositor: CompositorPreferences,
    pub user_agent: UserAgentPlatform,
    pub execution_context: ExecutionContextPreferences,
    pub media: MediaServices,
    pub pointer_devices: Arc<dyn Fn() -> pointer_device::PointerDevices + Send + Sync>,
    pub system_colors: Arc<dyn Fn() -> Option<style_values::NativeSystemColors> + Send + Sync>,
    /// Host capacity at context creation. The embedder decides worker
    /// budgets and what to expose when the capacity is unknown.
    pub available_parallelism: Option<std::num::NonZeroUsize>,
    pub presentation_thread: ThreadInitializer,
    pub create_timer: TimerProvider,
}

/// Portable defaults for standalone pages. No system discovery, window
/// libraries, device initialization or process-global provider registry.
impl Default for ContextOptions {
    fn default() -> Self {
        Self::new(Default::default())
    }
}

impl ContextOptions {
    pub fn new(fonts: font::Fonts) -> Self {
        Self {
            memory: Arc::new(memory::MemoryInfo::default),
            http: NetworkTransport::default(),
            fonts,
            input: Default::default(),
            desktop_maximum_page_scale: 4.0,
            theme: Default::default(),
            compositor: Default::default(),
            user_agent: Default::default(),
            execution_context: Default::default(),
            media: Default::default(),
            pointer_devices: Arc::new(pointer_device::PointerDevices::default),
            system_colors: Arc::new(|| None),
            available_parallelism: None,
            presentation_thread: Arc::new(|| {}),
            create_timer: portable_timer_provider(),
        }
    }
}
