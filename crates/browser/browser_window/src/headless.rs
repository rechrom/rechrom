//! The offscreen display and its event loop share the lifetime of one window.
use crate::{
    controller::{
        Command, DisplayTarget, FatalError, OrderedBeginFrameSource, Output, Surface, UserEvent,
        Viewport,
    },
    layout::BrowserLayout,
    BrowserWindow, WindowTarget,
};
use std::{
    io,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

/// Validate before creating a profile or any execution threads.
#[derive(Clone, Copy)]
pub struct Offscreen {
    viewport: Viewport,
    layout: Option<BrowserLayout>,
}

impl Offscreen {
    pub fn new(
        width: u32,
        height: u32,
        scale: f64,
        layout: Option<BrowserLayout>,
    ) -> io::Result<Self> {
        let mut viewport = Viewport::for_content(
            width,
            height,
            scale,
            layout.map_or(0, BrowserLayout::controls_height),
        );
        viewport.toolbar_at_bottom = layout.is_some_and(|layout| layout.navigation.at_bottom);
        if !viewport.valid() {
            return Err(io::Error::other(
                "headless device viewport exceeds render target limits",
            ));
        }
        Ok(Self { viewport, layout })
    }
}

/// An offscreen window consumes its own messages without a native event loop.
pub struct Headless {
    receiver: mpsc::Receiver<UserEvent>,
    viewport: Viewport,
}

impl WindowTarget<Headless> {
    pub fn headless(
        surface: Offscreen,
        services: Arc<platform::host::WindowServices>,
        connect: impl FnOnce(
            platform::vsync::VSyncCallback,
        ) -> io::Result<Box<dyn platform::vsync::VSyncProvider>>,
    ) -> io::Result<Self> {
        let Offscreen { viewport, layout } = surface;
        let (events, receiver) = mpsc::channel();
        Ok(Self {
            bind: Box::new(move |controller| {
                // HeadlessScreen uses (0, 0) at the forced scale. Publish it
                // before exposing the endpoint to inspection commands.
                let _ = controller.commands().send(Command::WidgetScreenOrigin {
                    x_dip: 0,
                    y_dip: 0,
                    scale: viewport.scale,
                });
                Ok(BrowserWindow {
                    controller,
                    host: Headless { receiver, viewport },
                })
            }),
            surface: Surface {
                layout,
                services,
                viewport,
                display: viewport.virtual_display(),
                output: Output::new(move |event| {
                    let _ = events.send(event);
                }),
                target: DisplayTarget::Offscreen(Default::default()),
                frame_source: OrderedBeginFrameSource::new(connect)?,
            },
        })
    }
}

impl BrowserWindow<Headless> {
    pub fn run(self, address: &str, exit_after: Option<Duration>) -> io::Result<()> {
        self.pump_events(address.to_owned(), exit_after)
    }

    fn pump_events(
        self,
        mut current_location: String,
        exit_after: Option<Duration>,
    ) -> io::Result<()> {
        let Headless { receiver, viewport } = &self.host;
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
                    self.controller.report_page_error(&error);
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pump_events(
        receiver: mpsc::Receiver<UserEvent>,
        commands: mpsc::Sender<Command>,
        viewport: Viewport,
        address: String,
        exit_after: Option<Duration>,
    ) -> io::Result<()> {
        BrowserWindow {
            controller: crate::controller::Connection::from_sender(commands),
            host: Headless { receiver, viewport },
        }
        .pump_events(address, exit_after)
    }

    #[test]
    fn offscreen_rejects_invalid_targets_before_connecting() {
        for scale in [0., -1., f64::INFINITY, f64::NAN] {
            assert!(Offscreen::new(400, 300, scale, None).is_err());
        }
        assert!(Offscreen::new(4096, 4096, 4., None).is_err());
        assert!(Offscreen::new(400, 300, 2., None).is_ok());
    }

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
            .send(UserEvent::PageError(crate::controller::PageError {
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
            commands,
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
            commands,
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
            commands,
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
            commands,
            Viewport::for_content(1280, 800, 1.0, 86),
            "about:blank".into(),
            None,
        )
        .unwrap();
        assert!(matches!(command_receiver.try_recv(), Ok(Command::Stop)));
    }
}
