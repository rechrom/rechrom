//! Exercise the public application entry from an externally owned event loop.
//! The test uses memory buffers and headless services. No native window,
//! DevTools server or platform event loop is needed.
use browser_shell::{layout::BrowserLayout, Application, Options, UserEvent};
use platform::{
    display::{DisplayProvider, ScreenInfo, ScreenRect},
    host::{drag, output::*, window::*},
};
use std::{
    any::Any,
    cell::Cell,
    io,
    rc::Rc,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

struct Window;
impl PlatformWindow for Window {
    fn exit(&self) {
        panic!("unexpected window exit")
    }
    fn set_title(&self, _: &str) {}
    fn set_cursor(&self, _: &Cursor) {}
    fn set_ime_cursor_area(&self, _: CaretRect) {}
    fn set_ime_text_state(&self, _: Option<TextInputState>) {}
    fn start_drag(&self, _: drag::Start) {
        panic!("unexpected drag")
    }
}

struct Monitor(Rc<Cell<i32>>, f64);
impl DisplayProvider for Monitor {
    fn screen_info(&self) -> Option<ScreenInfo> {
        Some(ScreenInfo::new(
            ScreenRect::new(0, 0, self.0.get(), 800),
            self.1,
        ))
    }
}

struct Buffer {
    pixels: Vec<u32>,
    stride: usize,
}
impl HostPixelStorage for Buffer {
    fn pixels(&self) -> &[u32] {
        &self.pixels
    }
    fn pixels_mut(&mut self) -> &mut [u32] {
        &mut self.pixels
    }
    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}
impl OutputBuffer for Buffer {
    fn row_stride(&self) -> usize {
        self.stride
    }
    fn format(&self) -> PixelFormat {
        PixelFormat::Rgba8888
    }
    fn retained(&self) -> bool {
        false
    }
}

struct Target {
    frames: mpsc::Sender<[[u8; 3]; 2]>,
    content_y: usize,
}
impl OutputDevice for Target {
    fn invalidate_pending_presentations(&mut self) {}
    fn prepare_render_target(
        &mut self,
        size: OutputSize,
        _: u64,
        _: &[Rect],
    ) -> io::Result<Box<dyn OutputBuffer>> {
        Ok(Box::new(Buffer {
            pixels: vec![0; size.width as usize * size.height as usize],
            stride: size.width as usize,
        }))
    }
    fn present_prepared(
        &mut self,
        buffer: Box<dyn OutputBuffer>,
        _: u64,
        swap: SwapAck,
        present: Presentation,
    ) -> io::Result<()> {
        let sample = |y: usize| {
            let pixel = buffer.pixels()[y * buffer.row_stride() + 200].to_ne_bytes();
            [pixel[0], pixel[1], pixel[2]]
        };
        let _ = self.frames.send([
            sample(self.content_y.saturating_sub(1)),
            sample(self.content_y),
        ]);
        let now = Instant::now();
        swap(now, now);
        present(PresentationOutcome::Unavailable(
            PresentationUnavailableReason::OffscreenTarget,
        ));
        Ok(())
    }
}

#[test]
fn external_run_loop_keeps_the_document_and_surface_across_suspension() {
    exercise_window(Options::default(), 0, 1);
}

#[test]
fn mobile_toolbar_reserves_only_its_own_height() {
    let options = Options {
        layout: Some(BrowserLayout::MOBILE),
        ..Options::default()
    };
    exercise_window(options, 52, 2);
}

fn exercise_window(mut options: Options, toolbar_height: usize, scale: u32) {
    // Only the original document can acquire the marker. Reopening this URL
    // after changing monitors would produce a red page instead of green.
    options.address = concat!(
            "data:text/html,<!doctype html><style>body{background:red}",
            "body.ready{background:blue}@media(device-width:700px){body.ready{background:lime}}",
            "</style><body><script>if(screen.width===1200&&innerHeight===HEIGHT)document.body.className='ready'</script>"
        ).replace("HEIGHT", &(400 - toolbar_height).to_string());
    let (post, events) = mpsc::channel::<UserEvent>();
    let (target, pixels) = mpsc::channel();
    let width = Rc::new(Cell::new(1200));
    let services = platform_system::services();
    let timer = services.create_timer.clone();
    let mut app = Application::new(
        options,
        services,
        Arc::new(move |e| {
            let _ = post.send(e);
        }),
    )
    .unwrap();
    let metrics = WindowMetrics {
        pixels: OutputSize {
            width: 390 * scale,
            height: 400 * scale,
            scale: scale.into(),
        },
        origin_dip: Some((0, 0)),
        content_safe_area: None,
    };
    let binding = WindowBinding {
        metrics,
        display: Box::new(Monitor(width.clone(), scale.into())),
        controls: Rc::default(),
        services: platform_desktop::headless_services(),
        output: Box::new(Target {
            frames: target,
            content_y: toolbar_height * scale as usize,
        }),
        connect_vsync: Box::new(move |screen, notify| {
            assert_eq!(screen.rect.width, 1200);
            platform_system::vsync::timer(Duration::from_millis(16), &timer, notify)
        }),
    };

    let wait_for = |app: &mut Application, expected| {
        let until = Instant::now() + Duration::from_secs(12);
        let mut last = None;
        while Instant::now() < until {
            if let Ok(event) = events.recv_timeout(Duration::from_millis(10)) {
                app.handle_event(&Window, WindowEvent::Message(event));
            }
            for [top, content] in pixels.try_iter() {
                // Check both sides of the actual device-pixel boundary.
                let above = if toolbar_height == 0 {
                    expected
                } else {
                    [0xf1, 0xf3, 0xf4]
                };
                if content == expected && top == above {
                    return;
                }
                last = Some((top, content));
            }
        }
        panic!("expected pixel {expected:?}, last pixel {last:?}");
    };
    app.handle_event(&Window, WindowEvent::Attached(binding));
    wait_for(&mut app, [0, 0, 255]);
    app.handle_event(&Window, WindowEvent::Suspended);
    app.handle_event(&Window, WindowEvent::Suspended);
    width.set(700);
    app.handle_event(&Window, WindowEvent::Resumed(metrics));
    wait_for(&mut app, [0, 255, 0]);
    app.handle_event(&Window, WindowEvent::Exiting);
    app.finish().unwrap();
}
