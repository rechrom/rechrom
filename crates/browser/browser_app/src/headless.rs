//! Displayless host for the same Page, Compositor, Viz and Renderer pipeline.
//!
//! The application owns only an event mailbox and an offscreen render target;
//! no winit event loop, native display connection, or hidden window is created.
use crate::{
    browser_window::{BrowserWindow, BrowserWindowParams, WindowHandle},
    renderer_runtime::RendererRuntime,
    engine::{self, Command, FatalError, Output, UserEvent, Viewport},
    options::Options,
    window_surface::DisplayTarget,
};
use std::{
    io,
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};

pub fn run(
    options: Options,
    context_options: platform::ContextOptions,
    services: Arc<platform::host::WindowServices>,
    connect: impl FnOnce(platform::vsync::VSyncCallback)
        -> io::Result<Box<dyn platform::vsync::VSyncProvider>>,
) -> Result<(), Box<dyn std::error::Error>> {
    run_inner(options, context_options, services, connect, #[cfg(feature = "cdp")] |_| Ok(()))
}

#[cfg(feature = "cdp")]
pub fn run_with_cdp(
    options: Options,
    context_options: platform::ContextOptions,
    services: Arc<platform::host::WindowServices>,
    connect: impl FnOnce(platform::vsync::VSyncCallback)
        -> io::Result<Box<dyn platform::vsync::VSyncProvider>>,
    ready: impl FnOnce(crate::CdpEndpoint) -> io::Result<()>,
) -> Result<(), Box<dyn std::error::Error>> {
    run_inner(options, context_options, services, connect, ready)
}

fn run_inner(
    mut options: Options,
    context_options: platform::ContextOptions,
    services: Arc<platform::host::WindowServices>,
    connect: impl FnOnce(platform::vsync::VSyncCallback)
        -> io::Result<Box<dyn platform::vsync::VSyncProvider>>,
    #[cfg(feature = "cdp")] ready: impl FnOnce(crate::CdpEndpoint) -> io::Result<()>,
) -> Result<(), Box<dyn std::error::Error>> {
    options.validate_layout()?;
    let mut viewport = Viewport::for_content(
        options.width, options.height, options.device_scale_factor, options.chrome_height(),
    );
    viewport.toolbar_at_bottom = options.bottom_navigation();
    if !viewport.valid() {
        return Err(
            io::Error::other("headless device viewport exceeds render target limits").into(),
        );
    }
    let profile = crate::profile::Profile::open(options.user_data_dir.as_deref());
    let context = crate::browser_context::create(context_options, &options, true, &profile)?;
    let frame_source = crate::begin_frame_source::OrderedBeginFrameSource::new(connect)?;
    let mailbox: engine::FrameMailbox = Arc::new(Mutex::new(None));
    let (events, receiver) = mpsc::channel();
    let output = Output {
        mailbox,
        notify: Arc::new(move |event| {
            let _ = events.send(event);
        }),
    };
    let params = BrowserWindowParams {
        layout: options.layout,
        display: viewport.virtual_display(),
        services,
        viewport,
        output,
        target: DisplayTarget::Offscreen(Default::default()),
        frame_source,
        config: crate::app::presentation_config(true, &options),
        scheduler: options.take_display_scheduler(),
    };
    let renderer = RendererRuntime::new(&context, options.main_thread_policy)?;
    let window = BrowserWindow::spawn(
        context,
        renderer,
        params,
        options.address.clone(),
        options.page_preferences()?,
    )?;
    // Headless Chromium places its window at the screen origin
    // (headless/lib/browser/headless_screen.cc: HeadlessScreen's one display
    // at gfx::Rect(window_size); HeadlessWebContentsImpl bounds
    // gfx::Rect(window_size)), so the widget's ScreenInfo is (0, 0) at the
    // forced device scale. The native host publishes the real window origin
    // instead; without one, screen-placed UI (ShowNonLocatedContextMenu,
    // selection context menus from touch) has no widget geometry.
    let _ = window.commands().send(Command::WidgetScreenOrigin {
        x_dip: 0,
        y_dip: 0,
        scale: viewport.scale,
    });
    #[cfg(feature = "cdp")]
    ready(window.cdp.as_ref().unwrap().clone())?;
    pump_events(
        receiver,
        window,
        viewport,
        options.address,
        options.exit_after,
    )?;
    Ok(())
}

fn pump_events(
    receiver: mpsc::Receiver<UserEvent>,
    _window: WindowHandle,
    viewport: Viewport,
    mut current_location: String,
    exit_after: Option<Duration>,
) -> io::Result<()> {
    let deadline = exit_after.map(|duration| Instant::now() + duration);
    let mut frame_ready = false;
    let mut terminal_page_error = None;
    let result = loop {
        let event = if let Some(deadline) = deadline {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break Ok(());
            };
            match receiver.recv_timeout(remaining) {
                Ok(event) => event,
                Err(mpsc::RecvTimeoutError::Timeout | mpsc::RecvTimeoutError::Disconnected) => {
                    break Ok(());
                }
            }
        } else {
            match receiver.recv() {
                Ok(event) => event,
                Err(_) => break Ok(()),
            }
        };
        match event {
            UserEvent::StartSystemDrag(start) => {
                start.fail(platform::host::drag::Failure::Unsupported)
            }
            UserEvent::CloseWindow => break Ok(()),
            UserEvent::FrameReady => {
                if !frame_ready {
                    frame_ready = true;
                    println!(
                        "headless-frame-ready\t{}x{}\tscale={}",
                        viewport.logical_width(),
                        viewport.content_height(),
                        viewport.scale
                    );
                }
            }
            UserEvent::Location(address) => {
                browser_tracing::register_target(1, "Page", &address);
                current_location = address;
            }
            UserEvent::Message(message) => eprintln!("page: {message}"),
            UserEvent::PageError(error) => {
                #[cfg(feature = "cdp")]
                if let Some(cdp) = &_window.cdp {
                    cdp.page_error(error.json());
                }
                error.emit_stderr();
                if error.terminal && terminal_page_error.is_none() {
                    terminal_page_error = Some(error);
                }
            }
            UserEvent::Fatal(FatalError { source, message }) => {
                eprintln!(
                    "rechrom-fatal\t{}",
                    serde_json::json!({
                        "source": source,
                        "message": &message,
                        "url": &current_location,
                    })
                );
                break Err(io::Error::other(format!("{source}: {message}")));
            }
            // Native UI effects have no displayless recipient.
            UserEvent::BrowserMessage(_)
            | UserEvent::FrameSwapCompleted(_)
            | UserEvent::ChromeDragRegions { .. }
            | UserEvent::CursorChanged(_)
            | UserEvent::TouchTextInput { .. }
            | UserEvent::TextInputChanged { .. } => {}
        }
    };
    println!("headless-closed");
    result.and_then(|()| {
        if let Some(error) = terminal_page_error {
            Err(io::Error::other(error.unavailable()))
        } else {
            Ok(())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewport_keeps_toolbar_outside_requested_css_page() {
        for scale in [1.0, 1.25, 2.0] {
            let viewport = Viewport::for_content(1280, 800, scale, 86);
            assert!(viewport.valid());
            assert_eq!(viewport.logical_width(), 1280.0);
            assert_eq!(viewport.content_height(), 800.0);
            assert_eq!(viewport.scale, scale);
            assert_eq!(
                viewport.height,
                (800.0 * scale) as u32 + viewport.toolbar_pixels()
            );
        }
    }

    #[test]
    fn close_stops_engine_without_waiting_for_a_presented_frame() {
        let (events, receiver) = mpsc::channel();
        let (commands, command_receiver) = mpsc::channel();
        // A terminal Page failure remains observable until the host closes;
        // headless smoke runs must not report success after logging a panic.
        events
            .send(UserEvent::PageError(crate::page_error::PageError {
                document: (1, 7),
                url: "https://page.test/".into(),
                stage: "compositor",
                kind: "error",
                terminal: true,
                message: "test Page failure".into(),
                resource_url: None,
                stack: None,
            }))
            .unwrap();
        events.send(UserEvent::CloseWindow).unwrap();
        let error = pump_events(
            receiver,
            WindowHandle::new(commands),
            Viewport::for_content(1280, 800, 1.0, 86),
            "about:blank".into(),
            None,
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Page 1/7 stopped (compositor): test Page failure"
        );
        assert!(matches!(command_receiver.try_recv(), Ok(Command::Stop)));
    }

    #[test]
    fn deadline_stops_engine_even_when_events_are_queued() {
        let (events, receiver) = mpsc::channel();
        let (commands, command_receiver) = mpsc::channel();
        events.send(UserEvent::FrameReady).unwrap();
        pump_events(
            receiver,
            WindowHandle::new(commands),
            Viewport::for_content(1280, 800, 1.0, 86),
            "about:blank".into(),
            Some(Duration::ZERO),
        )
        .unwrap();
        assert!(matches!(command_receiver.try_recv(), Ok(Command::Stop)));
    }

    #[test]
    fn fatal_event_returns_error_and_stops_engine() {
        let (events, receiver) = mpsc::channel();
        let (commands, command_receiver) = mpsc::channel();
        events
            .send(UserEvent::Fatal(FatalError::new("display", "test failure")))
            .unwrap();
        let error = pump_events(
            receiver,
            WindowHandle::new(commands),
            Viewport::for_content(1280, 800, 1.0, 86),
            "about:blank".into(),
            None,
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "display: test failure");
        assert!(matches!(command_receiver.try_recv(), Ok(Command::Stop)));
    }

    #[test]
    fn disconnected_events_stop_engine() {
        let (events, receiver) = mpsc::channel();
        let (commands, command_receiver) = mpsc::channel();
        drop(events);
        pump_events(
            receiver,
            WindowHandle::new(commands),
            Viewport::for_content(1280, 800, 1.0, 86),
            "about:blank".into(),
            None,
        )
        .unwrap();
        assert!(matches!(command_receiver.try_recv(), Ok(Command::Stop)));
    }
}
