//! Connect one native or offscreen surface to the selected renderer.
//! The UI owns shutdown. Each Page creates live engines on its own sequences.
use super::{
    begin_frame_source::OrderedBeginFrameSource, document, page, protocol::Inbox,
    root::BrowserRoot, tabs::Tabs, window_runtime, Command, Controller, DisplayProperties,
    DisplayTarget, Output, Viewport,
};
use crate::WindowOptions;
use browser::RasterFactory;
use browser_renderer::BrowserRenderer;
use std::{
    io,
    rc::{Rc, Weak},
    sync::{mpsc, Arc},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplayExecutor {
    #[default]
    DedicatedThread,
    CompositorThread,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DisplayConfig {
    pub raster: RasterFactory,
    pub display: fn(platform::font::FontRenderSettings) -> browser::DisplayEngines,
    pub display_executor: DisplayExecutor,
    pub capture_frames: bool,
    pub max_saved_frames: usize,
}

impl DisplayConfig {
    pub(crate) fn new(
        target: &DisplayTarget,
        raster: RasterFactory,
        display: fn(platform::font::FontRenderSettings) -> browser::DisplayEngines,
        max_saved_frames: usize,
    ) -> Self {
        Self {
            display_executor: if std::env::var_os("RUST_AI_DISPLAY_WITH_COMPOSITOR").is_some() {
                DisplayExecutor::CompositorThread
            } else {
                DisplayExecutor::DedicatedThread
            },
            capture_frames: matches!(target, DisplayTarget::Offscreen(_))
                || std::env::var_os("RECHROM_CAPTURE_FRAMES").is_some(),
            display,
            raster,
            max_saved_frames,
        }
    }
}

#[cfg(test)]
impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            display_executor: DisplayExecutor::DedicatedThread,
            capture_frames: false,
            display: browser::DisplayEngines::new,
            raster: browser::default_raster,
            max_saved_frames: 0,
        }
    }
}

/// A native binding or offscreen target, prepared on its owning sequence.
/// The frame source, output and event receiver always travel together.
pub(crate) struct Surface {
    pub(crate) services: Arc<platform::host::WindowServices>,
    pub(crate) layout: Option<crate::layout::BrowserLayout>,
    pub(crate) viewport: Viewport,
    pub(crate) output: Output,
    pub(crate) target: DisplayTarget,
    pub(crate) frame_source: OrderedBeginFrameSource,
    pub(crate) display: DisplayProperties,
}

/// The single owner of window shutdown. DevTools can clone the command
/// sender and IME callbacks borrow it weakly without extending this lifetime.
pub(crate) struct Connection {
    commands: Rc<mpsc::Sender<Command>>,
    #[cfg(feature = "cdp")]
    cdp: Option<crate::CdpEndpoint>,
}

impl Connection {
    #[cfg(test)]
    pub(crate) fn from_sender(commands: mpsc::Sender<Command>) -> Self {
        Self {
            commands: Rc::new(commands),
            #[cfg(feature = "cdp")]
            cdp: None,
        }
    }

    #[cfg(feature = "cdp")]
    pub(crate) fn cdp(&self) -> Option<&crate::CdpEndpoint> {
        self.cdp.as_ref()
    }

    #[cfg(feature = "cdp")]
    pub(crate) fn report_page_error(&self, error: &super::page_error::PageError) {
        if let Some(cdp) = &self.cdp {
            cdp.page_error(error.json());
        }
    }

    pub(crate) fn commands(&self) -> &mpsc::Sender<Command> {
        &self.commands
    }

    pub(crate) fn weak_commands(&self) -> Weak<mpsc::Sender<Command>> {
        Rc::downgrade(&self.commands)
    }

    /// Connect a window to its selected browser context and renderer.
    /// Dropping the returned handle requests shutdown on the host sequence.
    pub(crate) fn new(
        context: Arc<browser::BrowserContext>,
        renderer: BrowserRenderer,
        options: WindowOptions,
        surface: Surface,
    ) -> io::Result<Self> {
        let Surface {
            services,
            layout,
            viewport,
            output,
            target,
            frame_source,
            display,
        } = surface;
        if !viewport.valid() {
            return Err(io::Error::other("invalid window viewport"));
        }
        let WindowOptions {
            address,
            preferences,
            pages,
            raster,
            display: engines,
            max_saved_frames,
            scheduler,
        } = options;
        let config = DisplayConfig::new(&target, raster, engines, max_saved_frames);
        let (sender, commands) = mpsc::channel();
        let queue = sender.clone();
        let sources = frame_source.bind(Arc::new(move |frame| {
            let _ = queue.send(Command::BeginFrame(frame));
        }))?;
        let routes = page::FrameRoutes::connect(&sources.compositor)?;
        let initialize = context.options.presentation_thread.clone();
        #[cfg(feature = "cdp")]
        let mailbox = matches!(target, DisplayTarget::Window(_)).then(|| output.mailbox.clone());
        let frames = window_runtime::spawn(
            initialize.clone(),
            context.options.fonts.render,
            context.memory_allocator.child("WindowRaster"),
            config,
            scheduler,
            target,
            output.clone(),
            sources.display,
        )?;
        let (inbox, events) = Inbox::connect(commands, initialize.clone())?;
        // The initial tab must exist when BrowserRoot builds the toolbar HTML.
        let tabs = Tabs::new();
        #[cfg(feature = "cdp")]
        let cdp = crate::CdpEndpoint::new(
            sender.clone(),
            viewport,
            mailbox,
            &tabs.active,
            &address,
            layout.is_some(),
        );
        let handle = Self {
            commands: Rc::new(sender),
            #[cfg(feature = "cdp")]
            cdp: Some(cdp.clone()),
        };
        let pages = page::Host {
            widget_screen_origin: None,
            renderer,
            routes,
            source: sources.compositor,
            frames,
            window: document::Window {
                assembly: pages,
                preferences,
                context,
                services,
                events,
            },
        };
        let toolbar = layout
            .map(|layout| BrowserRoot::new(&pages, layout, &tabs, viewport, &display))
            .transpose()?;
        std::thread::Builder::new()
            .name("browser-host".into())
            .spawn(move || {
                initialize();
                let _trace_scope = browser_tracing::scope(browser_tracing::Context {
                    target_id: page::CONTENT_TRACE_TARGET,
                    ..Default::default()
                });
                let controller = Controller::new(
                    pages,
                    tabs,
                    toolbar,
                    viewport,
                    display,
                    output,
                    #[cfg(feature = "cdp")]
                    cdp,
                );
                controller.run(address, inbox);
            })?;
        Ok(handle)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
    }
}
