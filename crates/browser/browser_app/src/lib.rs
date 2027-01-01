//! Shared browser application for a single window.
//!
//! Pass a live session and renderer to [`BrowserApp::new`]. Run it with a
//! window loop, use [`BrowserApp::run_headless`], or bind [`Application`]
//! to an external UI sequence with [`Application::attach_browser`].
//! Standalone pages can use `browser` directly.
#![allow(non_snake_case)]

mod app;
mod crash;
mod headless;
mod options;
mod session;
#[cfg(feature = "devtools-panel")]
mod tools;

pub use app::{run, Application};
pub use browser::{
    CompositorFactories, PageFactories, image_decoder, image_encoder, intl, media, wasm_engine, webcrypto, CapturedHeap,
    CryptoCompletion, CryptoError, CryptoOperation, CryptoProvider, DefaultCryptoProvider,
    DefaultImageProvider, DefaultMediaProvider, HeapUsage, HostTimeZone, ImageEncoder,
    DiscardableMemoryAllocator, ImageProvider, IntlProvider, JavaScriptRuntime, MediaProvider, MemoryAllocator, MemoryReport,
    MemoryStats, QuickJsProvider, RuntimeOptions, ScriptRuntimeProvider, Wasm, WasmEngine,
    WasmProvider, WasmiProvider, WebFeature, WebFeatures,
};
pub use browser_renderer::{
    BrowserRenderer, CompositorThread, Executor, ExecutorTask, MainThreadPolicy, PageThreadScheduler,
};
pub use browser_window::{
    layout, normalize_address, BeginFrame, BeginFrameId, BrowserMessage,
    DisplaySchedulerEngine, FrameTiming, IDisplaySchedulerEngine, MountedPage, PageId, PageOptions,
    PendingSwapParams, UserEvent, WindowScheduler,
};
pub use session::BrowserSession;
pub mod web_modules;
pub use headless::run as run_headless;
pub use options::Options;
pub use platform::font::{FontProvider, FontServices};

#[cfg(feature = "cdp")]
pub use app::run_with_cdp;
#[cfg(feature = "cdp-diagnostics")]
pub use browser_window::analyze_snapshot;
#[cfg(all(feature = "cdp", not(target_arch = "wasm32")))]
pub use browser_window::CDPBackend;
#[cfg(all(feature = "cdp", not(target_arch = "wasm32")))]
use browser_window::InspectionHost;
#[cfg(all(feature = "cdp", target_arch = "wasm32"))]
pub use browser_window::InspectionHost;
#[cfg(feature = "cdp")]
pub use browser_window::{CdpChannel, CdpEndpoint, CdpError, CdpEvent, CdpTarget, TargetInfo};
#[cfg(feature = "cdp")]
pub use headless::run_with_cdp as run_headless_with_cdp;
#[cfg(feature = "devtools-ui")]
pub use tools::DevTools;

use browser_window::{BrowserWindow, Offscreen, WindowTarget};
use std::{io, sync::Arc};

/// The application owns the selected session and renderer. A native
/// window binding or an offscreen target supplies the presentation endpoint.
pub struct BrowserApp {
    renderer: BrowserRenderer,
    session: BrowserSession,
}

impl BrowserApp {
    /// Supply a renderer initialized for this session. Its queues and
    /// raster executor will be shared by all pages opened by the window.
    pub fn new(session: BrowserSession, renderer: BrowserRenderer) -> Self {
        Self { session, renderer }
    }

    pub fn context(&self) -> &Arc<browser::BrowserContext> {
        self.session.context()
    }

    pub(crate) fn options(&self) -> &Options {
        &self.session.options
    }

    pub(crate) fn offscreen_viewport(&self) -> Option<Offscreen> {
        self.session.offscreen
    }

    pub(crate) fn open_window<H>(
        &mut self,
        target: WindowTarget<H>,
    ) -> io::Result<BrowserWindow<H>> {
        let window = self.session.options.take_window_options()?;
        BrowserWindow::new(
            self.context().clone(),
            self.renderer.clone(),
            window,
            target,
        )
    }
}

/// Default composition for hosts that supply platform services only.
fn assemble(
    options: Options,
    platform: platform::ContextOptions,
    headless: bool,
) -> io::Result<BrowserApp> {
    let session = BrowserSession::new(options, platform, headless)?;
    let renderer = BrowserRenderer::new(
        session.page_thread_scheduler(),
        session.compositor_thread()?,
        session.raster_executor(),
    );
    Ok(BrowserApp::new(session, renderer))
}
