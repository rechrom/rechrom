//! Displayless host for the same Page, Compositor, Viz and Renderer pipeline.
//!
//! The application owns only an event mailbox and an offscreen render target;
//! no winit event loop, native display connection, or hidden window is created.
use crate::{options::Options, BrowserApp};
use browser_window::WindowTarget;
use std::{io, sync::Arc};

pub fn run(
    options: Options,
    context_options: platform::ContextOptions,
    services: Arc<platform::host::WindowServices>,
    connect: impl FnOnce(
        platform::vsync::VSyncCallback,
    ) -> io::Result<Box<dyn platform::vsync::VSyncProvider>>,
) -> Result<(), Box<dyn std::error::Error>> {
    crate::assemble(options, context_options, true)?.run_headless(services, connect)
}

#[cfg(feature = "cdp")]
pub fn run_with_cdp(
    options: Options,
    context_options: platform::ContextOptions,
    services: Arc<platform::host::WindowServices>,
    connect: impl FnOnce(
        platform::vsync::VSyncCallback,
    ) -> io::Result<Box<dyn platform::vsync::VSyncProvider>>,
    ready: impl FnOnce(crate::CdpEndpoint) -> io::Result<()>,
) -> Result<(), Box<dyn std::error::Error>> {
    crate::assemble(options, context_options, true)?.run_headless_with_cdp(services, connect, ready)
}

impl BrowserApp {
    pub fn run_headless(
        self,
        services: Arc<platform::host::WindowServices>,
        connect: impl FnOnce(
            platform::vsync::VSyncCallback,
        ) -> io::Result<Box<dyn platform::vsync::VSyncProvider>>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        run_browser(
            self,
            services,
            connect,
            #[cfg(feature = "cdp")]
            |_| Ok(()),
        )
    }

    #[cfg(feature = "cdp")]
    pub fn run_headless_with_cdp(
        self,
        services: Arc<platform::host::WindowServices>,
        connect: impl FnOnce(
            platform::vsync::VSyncCallback,
        ) -> io::Result<Box<dyn platform::vsync::VSyncProvider>>,
        ready: impl FnOnce(crate::CdpEndpoint) -> io::Result<()>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        run_browser(self, services, connect, ready)
    }
}

fn run_browser(
    mut browser: BrowserApp,
    services: Arc<platform::host::WindowServices>,
    connect: impl FnOnce(
        platform::vsync::VSyncCallback,
    ) -> io::Result<Box<dyn platform::vsync::VSyncProvider>>,
    #[cfg(feature = "cdp")] ready: impl FnOnce(crate::CdpEndpoint) -> io::Result<()>,
) -> Result<(), Box<dyn std::error::Error>> {
    let viewport = browser.offscreen_viewport().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a headless browser session",
        )
    })?;
    let window = browser.open_window(WindowTarget::headless(viewport, services, connect)?)?;
    #[cfg(feature = "cdp")]
    ready(window.cdp().unwrap().clone())?;
    let options = browser.options();
    window.run(&options.address, options.exit_after)?;
    Ok(())
}
