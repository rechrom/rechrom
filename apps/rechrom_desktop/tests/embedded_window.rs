//! Exercise the public application entry from an externally owned event loop.
//! The test uses memory buffers and headless services. No native window,
//! DevTools server or platform event loop is needed.
use browser_app::{layout::BrowserLayout, Application, Options, UserEvent};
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

struct Window(Cell<Option<TextInputState>>);
impl PlatformWindow for Window {
    fn exit(&self) {
        panic!("unexpected window exit")
    }
    fn set_title(&self, _: &str) {}
    fn set_cursor(&self, _: &Cursor) {}
    fn set_ime_cursor_area(&self, _: CaretRect) {}
    fn set_ime_text_state(&self, state: Option<TextInputState>) {
        self.0.set(state);
    }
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
    frames: mpsc::Sender<[[u8; 3]; 3]>,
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
            sample(self.content_y + 34),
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
fn mobile_touches_navigate_scroll_restore_tabs_and_pinch() {
    let options = Options {
        layout: Some(BrowserLayout::MOBILE),
        touch_zoom: true,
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

    let window = Window(Cell::default());
    let wait_for_pixel = |app: &mut Application, expected, popup: bool| {
        let until = Instant::now() + Duration::from_secs(12);
        let mut last = None;
        while Instant::now() < until {
            if let Ok(event) = events.recv_timeout(Duration::from_millis(10)) {
                app.handle_event(&window, WindowEvent::Message(event));
            }
            for [top, content, menu] in pixels.try_iter() {
                let content = if popup { menu } else { content };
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
    let wait_for = |app: &mut Application, expected| wait_for_pixel(app, expected, false);
    app.handle_event(&window, WindowEvent::Attached(binding));
    wait_for(&mut app, [0, 0, 255]);
    app.handle_event(&window, WindowEvent::Suspended);
    app.handle_event(&window, WindowEvent::Suspended);
    width.set(700);
    app.handle_event(&window, WindowEvent::Resumed(metrics));
    wait_for(&mut app, [0, 255, 0]);
    if toolbar_height > 0 {
        // Exercise the native touch path, including the generated gesture,
        // address focus, IME feedback and the next document's final pixels.
        use input_events::*;
        let sequence = Cell::new(0);
        let packet = |app: &mut Application, kind, points| {
            sequence.set(sequence.get() + 1);
            app.handle_event(
                &window,
                WindowEvent::Input(InputEvent::Touch(TouchEvent {
                    timestamp: Some(Instant::now()),
                    r#type: kind,
                    points,
                    unique_touch_event_id: sequence.get(),
                    touch_start_or_first_touch_move: kind == TouchEventType::kStart,
                    ..Default::default()
                })),
            );
        };
        let contact = |pointer_id, x, y, state| TouchPoint {
            pointer_id,
            state,
            position: Offset { x, y },
            ..Default::default()
        };
        let touch = |app: &mut Application, kind, x, y| {
            let state = match kind {
                TouchEventType::kStart => TouchPointState::kPressed,
                TouchEventType::kMove => TouchPointState::kMoved,
                TouchEventType::kEnd => TouchPointState::kReleased,
                _ => unreachable!(),
            };
            packet(app, kind, vec![contact(0, x, y, state)]);
        };
        let tap = |app: &mut Application, x, y| {
            touch(app, TouchEventType::kStart, x, y);
            touch(app, TouchEventType::kEnd, x, y);
        };
        let wait_for_editor =
            |app: &mut Application, label: &str, accept: fn(&TextInputState) -> bool| {
                let until = Instant::now() + Duration::from_secs(8);
                let mut last = None;
                loop {
                    if let Some(state) = window.0.take() {
                        if accept(&state) {
                            break;
                        }
                        last = Some(state);
                    }
                    assert!(
                        Instant::now() < until,
                        "expected {label}, last editor {last:?}"
                    );
                    if let Ok(event) = events.recv_timeout(Duration::from_millis(10)) {
                        app.handle_event(&window, WindowEvent::Message(event));
                    }
                }
            };
        tap(&mut app, 120., 26.);
        wait_for_editor(&mut app, "selected address", |s| {
            !s.text.is_empty() && s.selection == (0..s.text.len())
        });
        app.handle_event(
            &window,
            WindowEvent::Input(InputEvent::TextInput(TextInputEvent {
                text: concat!(
                    "data:text/html,<style>body{margin:0;background:cyan;height:3000px}",
                    "div{height:80px;background:magenta}",
                    "input{position:relative;top:12px;left:12px;width:170px;height:48px}",
                    "section{margin-left:118px;background:lime;height:2920px}</style>",
                    "<body><div><input></div><section></section>"
                )
                .into(),
                ..Default::default()
            })),
        );
        app.handle_event(
            &window,
            WindowEvent::Keyboard(KeyboardInput {
                key: KeyEvent {
                    key: "Enter".into(),
                    code: "Enter".into(),
                    key_code: 13,
                    r#type: KeyEventType::kDown,
                    ..Default::default()
                },
                character: Some("\r".into()),
            }),
        );
        wait_for(&mut app, [255, 0, 255]);

        // Switch from the address editor to a real page editor. Preedit is
        // replaced on commit, and UIKit's ranges include both surrogate units.
        tap(&mut app, 120., 86.);
        wait_for_editor(&mut app, "empty input", |s| s.text.is_empty());
        use CompositionEventType::{kEnd, kStart, kUpdate};
        for (phase, data, selection) in [
            (kStart, "", None),
            (kUpdate, "ni", Some((2, 2))),
            (kEnd, "你", None),
        ] {
            app.handle_event(
                &window,
                WindowEvent::Input(InputEvent::Composition(CompositionEvent {
                    r#type: phase,
                    data: data.into(),
                    selection,
                    ..Default::default()
                })),
            );
            if phase == kUpdate {
                wait_for_editor(&mut app, "marked text", |s| {
                    s.composition == Some(0..2) && s.text == [110, 105]
                });
            }
        }
        app.handle_event(
            &window,
            WindowEvent::Input(InputEvent::TextInput(TextInputEvent {
                text: "好🙂".into(),
                ..Default::default()
            })),
        );
        wait_for_editor(&mut app, "committed Chinese and emoji", |s| {
            s.composition.is_none()
                && s.selection == (4..4)
                && String::from_utf16_lossy(&s.text) == "你好🙂"
        });
        touch(&mut app, TouchEventType::kStart, 180., 300.);
        for y in [270., 240., 210., 180., 150.] {
            std::thread::sleep(Duration::from_millis(16));
            touch(&mut app, TouchEventType::kMove, 180., y);
        }
        touch(&mut app, TouchEventType::kEnd, 180., 150.);
        wait_for(&mut app, [0, 255, 255]);

        tap(&mut app, 364., 26.); // New tab
        wait_for(&mut app, [253, 254, 254]);
        tap(&mut app, 320., 26.); // Tab picker
        wait_for_pixel(&mut app, [255, 255, 255], true);
        tap(&mut app, 175., 80.); // Close tab
        wait_for(&mut app, [0, 255, 255]);

        // The sample is at x=100 DIP, left of the green section. A pinch
        // about x=195 brings the section under it. Vertical scrolling cannot.
        use TouchPointState::{kMoved, kPressed, kReleased, kStationary};
        let pair = |app: &mut Application, kind, left, a, right, b| {
            packet(
                app,
                kind,
                vec![contact(0, left, 210., a), contact(1, right, 210., b)],
            );
        };
        touch(&mut app, TouchEventType::kStart, 145., 210.);
        pair(
            &mut app,
            TouchEventType::kStart,
            145.,
            kStationary,
            245.,
            kPressed,
        );
        for delta in (10..=110).step_by(10) {
            std::thread::sleep(Duration::from_millis(16));
            let left = 145. - f64::from(delta);
            let right = 245. + f64::from(delta);
            pair(
                &mut app,
                TouchEventType::kMove,
                left,
                kMoved,
                right - 10.,
                kStationary,
            );
            pair(
                &mut app,
                TouchEventType::kMove,
                left,
                kStationary,
                right,
                kMoved,
            );
        }
        pair(
            &mut app,
            TouchEventType::kEnd,
            35.,
            kStationary,
            355.,
            kReleased,
        );
        touch(&mut app, TouchEventType::kEnd, 35., 210.);
        wait_for(&mut app, [0, 255, 0]);
    }
    app.handle_event(&window, WindowEvent::Exiting);
    app.finish().unwrap();
}
