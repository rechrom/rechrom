//! Connect one native or offscreen surface to the selected renderer.
//! The UI owns shutdown. Each Page creates live engines on its own sequences.
use super::{
    document, page, protocol::Inbox,
    root::BrowserRoot, tabs::Tabs, Command, Controller, DisplayProperties,
    DisplayTarget, Output, Viewport,
};
use crate::WindowOptions;
use window_compositor::{DisplayConfig, OrderedBeginFrameSource, WindowCompositor};
use browser_renderer::BrowserRenderer;
use std::{
    io,
    rc::{Rc, Weak},
    sync::{mpsc, Arc},
};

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
        let initialize = context.options.presentation_thread.clone();
        #[cfg(feature = "cdp")]
        let mailbox = matches!(target, DisplayTarget::Window(_)).then(|| output.mailbox.clone());
        let compositor = WindowCompositor::new(
            initialize.clone(),
            context.options.fonts.render,
            context.memory_allocator.child("WindowRaster"),
            config,
            scheduler,
            target,
            Arc::new(output.clone()),
            sources,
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
            compositor,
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
