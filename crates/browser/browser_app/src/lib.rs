//! Shared browser application for a single window.
//!
//! Concrete apps select a layout and inject platform services. Use [`run`]
//! with a blocking window loop or own an [`Application`] and deliver events
//! from the native UI sequence. Standalone pages can use `browser` directly.
#![allow(non_snake_case)]

mod app;
mod begin_frame_source;
mod browser_context;
mod browser_window;
mod chrome;
mod color_chooser;
mod crash_report;
#[cfg(feature = "cdp")]
mod devtools_drag;
#[cfg(feature = "cdp")]
mod devtools_host;
mod display;
mod engine;
mod favicon;
mod file_chooser;
mod headless;
mod input;
mod input_surface_routing;
#[cfg(feature = "cdp")]
mod inspector;
pub mod layout;
mod mount;
mod navigation;
mod options;
mod page_dom;
mod page_error;
mod page_presentation;
mod page_runtime;
mod presentation_runtime;
mod profile;
mod renderer_runtime;
mod scheduler;
#[cfg(feature = "cdp")]
mod screencast;
mod tabs;
mod user_agent_metadata;
mod views;
mod thread_stack;
mod touch_selection;
mod window_compositor;
mod window_runtime;
mod window_surface;
mod worker_threads;

pub use app::{run, Application};
pub use browser::{
    CapturedHeap, HeapUsage, MemoryAllocator, MemoryReport, MemoryStats,
    image_decoder, DefaultImageProvider, ImageProvider,
    HostTimeZone, JavaScriptRuntime, QuickJsProvider, RuntimeOptions, ScriptRuntimeProvider,
    intl, media, wasm_engine, webcrypto, CryptoCompletion, CryptoError, CryptoOperation, CryptoProvider,
    DefaultCryptoProvider, DefaultMediaProvider, MediaProvider, IntlProvider, Wasm, WasmEngine, WasmProvider, WasmiProvider, WebFeature,
    WebFeatures,
};
pub mod web_modules;
/// Opaque work posted to the UI sequence. Deliver it through WindowEvent::Message.
pub struct UserEvent(engine::UserEvent);
pub use headless::run as run_headless;
pub use options::{normalize_address, MainThreadPolicy, Options};
pub use platform::font::{FontProvider, FontServices};

#[cfg(feature = "cdp")]
pub use devtools_backend::{CdpChannel, CdpError, CdpEvent, CdpTarget, TargetInfo};
#[cfg(feature = "cdp")]
pub use devtools_host::CdpEndpoint;
#[cfg(feature = "cdp-diagnostics")]
pub use inspector::tracing::analyze_snapshot;
#[cfg(feature = "cdp")]
pub use app::run_with_cdp;
#[cfg(feature = "cdp")]
pub use headless::run_with_cdp as run_headless_with_cdp;

#[cfg(feature = "devtools-ui")]
mod tools_page;
#[cfg(feature = "devtools-ui")]
pub use tools_page::DevTools;
pub use mount::{MountedPage, PageId, PageOptions};
