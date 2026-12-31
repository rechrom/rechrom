use crate::{
    crash::{CrashReport, CrashReportSink, JsonCrashReportSink},
    options::Options,
    BrowserApp,
};
use browser_window::{BrowserWindow, WindowAction, WindowTarget};
use platform::host::window::{PlatformWindow, WindowBinding, WindowEvent, WindowOptions};
use std::{io, sync::Arc};

/// Convenience entry for hosts that own a blocking window event loop.
pub fn run(
    options: Options,
    context_options: platform::ContextOptions,
    events: impl platform::host::window::WindowEventLoop<crate::UserEvent>,
) -> Result<(), Box<dyn std::error::Error>> {
    crate::assemble(options, context_options, false)?.run(events)
}

#[cfg(feature = "cdp")]
type OnReady = Box<dyn FnOnce(crate::CdpEndpoint) -> io::Result<()>>;

#[cfg(feature = "cdp")]
pub fn run_with_cdp(
    options: Options,
    context_options: platform::ContextOptions,
    events: impl platform::host::window::WindowEventLoop<crate::UserEvent>,
    ready: impl FnOnce(crate::CdpEndpoint) -> io::Result<()> + 'static,
) -> Result<(), Box<dyn std::error::Error>> {
    crate::assemble(options, context_options, false)?.run_with_cdp(events, ready)
}

impl BrowserApp {
    pub fn run(
        self,
        events: impl platform::host::window::WindowEventLoop<crate::UserEvent>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        run_inner(
            self,
            events,
            #[cfg(feature = "cdp")]
            None,
        )
    }

    #[cfg(feature = "cdp")]
    pub fn run_with_cdp(
        self,
        events: impl platform::host::window::WindowEventLoop<crate::UserEvent>,
        ready: impl FnOnce(crate::CdpEndpoint) -> io::Result<()> + 'static,
    ) -> Result<(), Box<dyn std::error::Error>> {
        run_inner(self, events, Some(Box::new(ready)))
    }
}

fn run_inner(
    browser: BrowserApp,
    events: impl platform::host::window::WindowEventLoop<crate::UserEvent>,
    #[cfg(feature = "cdp")] ready: Option<OnReady>,
) -> Result<(), Box<dyn std::error::Error>> {
    let options = browser.options();
    let window = WindowOptions {
        title: "Rechrom".into(),
        size: (options.width, options.height),
        minimum_size: (320, 200),
    };
    let mut app = Application::attach_browser(browser, events.notifier())?;
    #[cfg(feature = "cdp")]
    {
        app.on_cdp_ready = ready;
    }
    events.run(window, |window, event| app.handle_event(window, event))?;
    app.finish()?;
    Ok(())
}

/// Owned by the UI sequence. Hosts with their own run loop retain this value
/// and call handle_event for the lifetime of the bound window.
pub struct Application {
    browser: BrowserApp,
    #[cfg(feature = "cdp")]
    on_cdp_ready: Option<OnReady>,
    browser_message: Option<Box<dyn Fn(&Application, crate::BrowserMessage)>>,
    current_location: String,
    crash_reports: Option<Box<dyn CrashReportSink>>,
    notify: Arc<dyn Fn(crate::UserEvent) + Send + Sync>,
    window: Option<BrowserWindow>,
    error: Option<String>,
    presented: u64,
}

impl Application {
    /// Sample this browser's allocation tree, including its live Pages.
    pub fn memory_stats(&self) -> Option<browser::MemoryStats> {
        self.browser.context().memory_allocator.stats()
    }

    /// This application's branch and a separate sample from its host.
    pub fn memory_report(&self) -> browser::MemoryReport {
        self.browser.context().memory_report()
    }

    /// The notifier must enqueue the supplied message on the owning UI
    /// sequence. It may be called on any browser thread.
    pub fn new(
        options: Options,
        context_options: platform::ContextOptions,
        notify: Arc<dyn Fn(crate::UserEvent) + Send + Sync>,
    ) -> io::Result<Self> {
        let browser = crate::assemble(options, context_options, false)?;
        Self::attach_browser(browser, notify)
    }

    /// Bind a fully assembled browser to an external event loop.
    pub fn attach_browser(
        browser: BrowserApp,
        notify: Arc<dyn Fn(crate::UserEvent) + Send + Sync>,
    ) -> io::Result<Self> {
        if browser.offscreen_viewport().is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a windowed browser session",
            ));
        }
        let options = browser.options();
        let current_location = options.address.clone();
        let crash_reports = options.working_directory.as_ref().map(|path| {
            Box::new(JsonCrashReportSink::new(path.join("rechrom-crash-reports")))
                as Box<dyn CrashReportSink>
        });
        Ok(Self {
            browser,
            #[cfg(feature = "cdp")]
            on_cdp_ready: None,
            browser_message: None,
            current_location,
            crash_reports,
            notify,
            window: None,
            error: None,
            presented: 0,
        })
    }

    /// Finish after the event loop exits and report any fatal host error.
    pub fn finish(mut self) -> io::Result<()> {
        self.error
            .take()
            .map_or(Ok(()), |error| Err(io::Error::other(error)))
    }

    fn stop(&mut self) {
        if let Some(window) = self.window.take() {
            self.presented += window.presented_frames();
        }
    }

    #[cfg(feature = "cdp")]
    /// Set the per-attachment backend factory after binding the window.
    /// None prevents new connections while an embedder loads the backend.
    pub fn set_cdp_backend(
        &self,
        factory: Option<fn() -> crate::InspectionHost>,
    ) -> Result<(), crate::CdpError> {
        self.window
            .as_ref()
            .and_then(BrowserWindow::cdp)
            .ok_or(crate::CdpError::NotReady)?
            .set_cdp_backend(factory);
        Ok(())
    }

    #[cfg(feature = "cdp")]
    /// Attach to this window after it has been bound. Commands are queued
    /// locally. The callback receives protocol messages on the session thread.
    pub fn get_cdp(
        &self,
        target: crate::CdpTarget,
        on_event: impl FnMut(crate::CdpEvent) + Send + 'static,
    ) -> Result<crate::CdpChannel, crate::CdpError> {
        self.window
            .as_ref()
            .and_then(BrowserWindow::cdp)
            .ok_or(crate::CdpError::NotReady)?
            .get_cdp(target, on_event)
    }

    /// Subscribe on the owning UI sequence. The callback may reply through
    /// this Application directly or arrange an asynchronous reply.
    pub fn on_browser_message(
        &mut self,
        listener: impl Fn(&Self, crate::BrowserMessage) + 'static,
    ) {
        self.browser_message = Some(Box::new(listener));
    }

    /// Mount a trusted host-supplied memory client independently of a tab or CDP.
    /// Echo the session so late responses cannot reach a replacement document.
    #[cfg(feature = "memory-panel")]
    pub fn mount_memory_panel(&self, html: String, session: u32) -> io::Result<crate::MountedPage> {
        let send = |kind: &'static str| {
            let notify = self.notify.clone();
            move || {
                notify(crate::UserEvent::browser_message(crate::BrowserMessage {
                    kind: kind.into(),
                    payload: session.to_string(),
                }))
            }
        };
        let close = send("memory.close");
        let sample = send("memory.sample");
        let options = crate::PageOptions::new(html)
            .with_title("Memory panel")
            .on_action(move |action| {
                if action == "close" {
                    close();
                }
            });
        let options = options.on_message(move |message| {
            if message == "sample" {
                sample();
            }
        });
        let panel = self.mount(options)?;
        panel.show_in("sidebar")?;
        Ok(panel)
    }

    /// Deliver to the attached browser controls, never the selected tab.
    pub fn send_browser_message(&self, message: crate::BrowserMessage) -> io::Result<()> {
        self.attached_window()?.send_browser_message(message)
    }

    /// Register a trusted Page on this window without creating a tab.
    pub fn mount(&self, options: crate::PageOptions) -> io::Result<crate::MountedPage> {
        self.attached_window()?.mount(options)
    }

    /// Bind a mounted page to a named element, or detach it with None.
    pub fn set_page(&self, element: &str, page: Option<crate::PageId>) -> io::Result<()> {
        self.attached_window()?.set_page(element, page)
    }

    pub(crate) fn attached_window(&self) -> io::Result<&BrowserWindow> {
        self.window
            .as_ref()
            .filter(|_| self.browser.options().layout.is_some())
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotConnected, "browser UI is not attached")
            })
    }

    #[cfg(feature = "devtools-ui")]
    pub(crate) fn tools_endpoint(&self) -> Result<crate::CdpEndpoint, crate::CdpError> {
        if self.browser.options().layout.is_none() {
            return Err(crate::CdpError::NotReady);
        }
        self.window
            .as_ref()
            .and_then(BrowserWindow::cdp)
            .cloned()
            .ok_or(crate::CdpError::NotReady)
    }

    fn fail(
        &mut self,
        window: &dyn PlatformWindow,
        source: &'static str,
        error: impl std::fmt::Display,
    ) {
        let message = error.to_string();
        eprintln!(
            "rechrom-fatal\t{}",
            serde_json::json!({
                "source": source,
                "message": &message,
                "url": &self.current_location,
            })
        );
        if let (Some(sink), Some(path)) = (
            &self.crash_reports,
            &self.browser.options().working_directory,
        ) {
            match sink.write(CrashReport {
                source,
                message: &message,
                url: &self.current_location,
                working_directory: path,
            }) {
                Ok(stored) => {
                    eprintln!("rechrom-crash-report\t{}", stored.latest_path.display());
                    eprintln!("rechrom-crash-archive\t{}", stored.archived_path.display());
                }
                Err(report_error) => {
                    eprintln!("rechrom-crash-report-error\t{report_error}");
                }
            }
        }
        self.error = Some(format!("{source}: {message}"));
        window.exit();
    }

    fn attach(&mut self, binding: WindowBinding) -> io::Result<()> {
        if self.window.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "window already attached",
            ));
        }
        let options = self.browser.options();
        let target = WindowTarget::native(
            binding,
            options.layout,
            self.notify.clone(),
            options.exit_after,
        )?;
        let window = self.browser.open_window(target)?;
        #[cfg(feature = "cdp")]
        if let Some(ready) = self.on_cdp_ready.take() {
            ready(window.cdp().unwrap().clone())?;
        }
        self.window = Some(window);
        Ok(())
    }

    pub fn handle_event(
        &mut self,
        window: &dyn PlatformWindow,
        event: WindowEvent<crate::UserEvent>,
    ) {
        let action = match event {
            WindowEvent::Attached(binding) => {
                if let Err(error) = self.attach(binding) {
                    self.fail(window, "app", error);
                }
                return;
            }
            WindowEvent::Exiting => {
                self.stop();
                println!("window-closed\tpresents={}", self.presented);
                return;
            }
            WindowEvent::CloseRequested | WindowEvent::Deadline => WindowAction::Close,
            WindowEvent::Error(error) => return self.fail(window, "app", error),
            event => match &mut self.window {
                Some(bound) => bound.handle_event(window, event),
                None => return,
            },
        };
        match action {
            WindowAction::None => {}
            WindowAction::Close => {
                self.stop();
                window.exit();
            }
            WindowAction::Location(address) => self.current_location = address,
            WindowAction::Message(message) => {
                if let Some(listener) = &self.browser_message {
                    listener(self, message);
                }
            }
            WindowAction::Fatal { source, message } => self.fail(window, source, message),
        }
    }
}

impl Drop for Application {
    fn drop(&mut self) {
        self.stop();
    }
}
