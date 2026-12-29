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
mod devtools_drag;
mod devtools_host;
mod display;
mod engine;
mod favicon;
mod file_chooser;
mod headless;
mod input;
mod input_surface_routing;
pub mod layout;
mod navigation;
mod options;
mod page_dom;
mod page_error;
mod page_presentation;
mod page_runtime;
mod presentation_runtime;
mod profile;
mod renderer_runtime;
mod sequence_manager;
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
