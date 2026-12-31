//! One window owns tabs, Page handles, input routing and presentation.
//! Supply a browser context and a live browser renderer to [`BrowserWindow::new`].
#![allow(non_snake_case)]

mod controller;
mod headless;
pub mod layout;
mod mount;
mod native;
mod navigation;

use browser_renderer::BrowserRenderer;
#[cfg(all(feature = "cdp", target_arch = "wasm32"))]
use controller::devtools_host::web as inspection;
#[cfg(feature = "devtools-ui")]
pub use controller::tools_page::open as open_devtools;
#[cfg(all(feature = "cdp", not(target_arch = "wasm32")))]
use devtools_backend as inspection;
use std::{io, sync::Arc};

use browser::MemoryAllocator;
pub use controller::chrome::browser_host::BrowserMessage;
pub use controller::presentation_runtime::CompositorFactories;
pub use headless::{Headless, Offscreen};
pub use mount::{MountedPage, PageId, PageOptions};
pub use native::{Native, UserEvent, WindowAction};
pub use navigation::normalize_address;
pub use browser::begin_frame_source::BeginFrame;
pub use viz::{
    BeginFrameId, DisplaySchedulerEngine, FrameTiming, IDisplaySchedulerEngine, PendingSwapParams,
};

/// The live scheduler moves to the display sequence with the window.
pub type WindowScheduler = Box<dyn IDisplaySchedulerEngine<BeginFrame> + Send>;

#[cfg(feature = "cdp")]
pub use crate::inspection::{CdpChannel, CdpError, CdpEvent, CdpTarget, TargetInfo};
#[cfg(feature = "cdp-diagnostics")]
pub use controller::devtools_host::tracing::analyze_snapshot;
#[cfg(all(feature = "cdp", target_arch = "wasm32"))]
pub use controller::devtools_host::web::InspectionHost;
#[cfg(feature = "cdp")]
pub use controller::devtools_host::CdpEndpoint;
#[cfg(all(feature = "cdp", not(target_arch = "wasm32")))]
pub use devtools_backend::CDPBackend;
#[cfg(all(feature = "cdp", not(target_arch = "wasm32")))]
pub use CDPBackend as InspectionHost;

/// The choices made by the browser, independent of the platform surface.
pub struct WindowOptions {
    pub address: String,
    pub preferences: browser::PagePreferences,
    pub compositor: crate::CompositorFactories,
    pub display: fn(platform::font::FontRenderSettings) -> browser::DisplayEngines,
    pub max_saved_frames: usize,
    pub scheduler: WindowScheduler,
}

/// A matched surface and event receiver. Native windows receive UI events,
/// while an offscreen window owns its blocking event loop.
pub struct WindowTarget<H> {
    surface: controller::Surface,
    bind: Box<dyn FnOnce(controller::Connection) -> io::Result<BrowserWindow<H>>>,
}

/// Dropping the window stops its controller before releasing the UI binding.
pub struct BrowserWindow<H = Native> {
    controller: controller::Connection,
    host: H,
}

impl<H> BrowserWindow<H> {
    pub fn new(
        context: Arc<browser::BrowserContext>,
        renderer: BrowserRenderer,
        options: WindowOptions,
        target: WindowTarget<H>,
    ) -> io::Result<Self> {
        let WindowTarget { surface, bind } = target;
        let controller = controller::Connection::new(context, renderer, options, surface)?;
        // A failed platform binding drops the connection and shuts down its controller.
        bind(controller)
    }

    #[cfg(feature = "cdp")]
    pub fn cdp(&self) -> Option<&CdpEndpoint> {
        self.controller.cdp()
    }
}
