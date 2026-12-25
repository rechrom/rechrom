//! Exercise the public application entry from an externally owned event loop.
//! The test uses memory buffers and headless services. No native window,
//! DevTools server or platform event loop is needed.
use browser_app::{layout::BrowserLayout, Application, Options, UserEvent};
use platform::{
    display::{DisplayProvider, ScreenInfo, ScreenRect},
    host::{drag, output::*, window::*},
    text_input::{CaretRect, ImeCommand, ImeCommands, TextInputProvider, TextInputState},
};
use std::{
    any::Any,
    cell::Cell,
    io,
    rc::Rc,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

#[derive(Clone, Default)]
struct TextInput {
    commands: ImeCommands,
    state: Rc<Cell<Option<TextInputState>>>,
    cancellations: Rc<Cell<usize>>,
}

impl TextInputProvider for TextInput {
    fn commands(&self) -> &ImeCommands {
        &self.commands
    }
    fn update_state(&self, state: Option<TextInputState>) {
        self.state.set(state);
    }
    fn update_geometry(&self, _: Option<CaretRect>) {}
    fn cancel_composition(&self) {
        self.cancellations.set(self.cancellations.get() + 1);
    }
}

struct Window;
impl PlatformWindow for Window {
    fn exit(&self) {
        panic!("unexpected window exit")
    }
    fn set_title(&self, _: &str) {}
    fn set_cursor(&self, _: &Cursor) {}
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
    format: PixelFormat,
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
        self.format
    }
    fn retained(&self) -> bool {
        false
    }
}

#[derive(Debug)]
struct Samples {
    top: [u8; 3],
    content: [u8; 3],
    band: [u8; 3],
    menu: [u8; 3],
    field: [u8; 3],
    field_shadow: [u8; 3],
    search: [[u8; 3]; 4],
}

struct Target {
    format: PixelFormat,
    on_frame: Box<dyn Fn(&dyn OutputBuffer) + Send>,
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
            format: self.format,
        }))
    }
    fn present_prepared(
        &mut self,
        buffer: Box<dyn OutputBuffer>,
        _: u64,
        swap: SwapAck,
        present: Presentation,
    ) -> io::Result<()> {
        (self.on_frame)(&*buffer);
        let now = Instant::now();
        swap(now, now);
        present(PresentationOutcome::Unavailable(
            PresentationUnavailableReason::OffscreenTarget,
        ));
        Ok(())
    }
}

impl Samples {
    fn read(buffer: &dyn OutputBuffer, content_y: usize) -> Self {
        let sample = |x: usize, y: usize| {
            let pixel = buffer.pixels()[y * buffer.row_stride() + x].to_ne_bytes();
            [pixel[0], pixel[1], pixel[2]]
        };
        let scale = buffer.row_stride() / 390;
        Self {
            top: sample(200, content_y.saturating_sub(1)),
            content: sample(200, content_y),
            band: sample(260 * scale, content_y + 72 * scale),
            menu: sample(200, content_y + 34),
            field: sample(200, 7 * scale),
            field_shadow: sample(200, 46 * scale),
            // The new-tab search field is centered at y=200 in this fixture.
            search: [10, 20, 369, 379].map(|x| sample(x * scale, 200 * scale)),
        }
    }
}

struct EmbeddedWindow {
    app: Application,
    events: mpsc::Receiver<UserEvent>,
    width: Rc<Cell<i32>>,
    metrics: WindowMetrics,
    client: TextInput,
}

fn attach_window(
    options: Options,
    services: platform::PlatformServices,
    scale: u32,
    height: u32,
    target: Target,
) -> EmbeddedWindow {
    let (post, events) = mpsc::channel::<UserEvent>();
    let width = Rc::new(Cell::new(1200));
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
            height: height * scale,
            scale: scale.into(),
        },
        origin_dip: Some((0, 0)),
        content_safe_area: None,
    };
    let client = TextInput::default();
    let binding = WindowBinding {
        text_input: Box::new(client.clone()),
        metrics,
        display: Box::new(Monitor(width.clone(), scale.into())),
        controls: Rc::default(),
        services: platform_desktop::headless_services(),
        output: Box::new(target),
        connect_vsync: Box::new(move |screen, notify| {
            assert_eq!(screen.rect.width, 1200);
            platform_system::vsync::timer(Duration::from_millis(16), &timer, notify)
        }),
    };

    app.handle_event(&Window, WindowEvent::Attached(binding));
    EmbeddedWindow {
        app,
        events,
        width,
        metrics,
        client,
    }
}

fn wait_for_frame<T: std::fmt::Debug>(
    app: &mut Application,
    events: &mpsc::Receiver<UserEvent>,
    pixels: &mpsc::Receiver<T>,
    label: &str,
    accept: impl Fn(&T) -> bool,
) -> T {
    let until = Instant::now() + Duration::from_secs(12);
    let mut last = None;
    while Instant::now() < until {
        for event in events.try_iter() {
            app.handle_event(&Window, WindowEvent::Message(event));
        }
        if let Ok(frame) = pixels.recv_timeout(Duration::from_millis(10)) {
            if accept(&frame) {
                return frame;
            }
            last = Some(frame);
        }
    }
    panic!("expected {label}, last pixels {last:?}");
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
    let mut services = platform_system::services();
    if toolbar_height > 0 {
        services.compositor.elastic_overscroll_on_root = true;
        services.compositor.stretch_overscroll = false;
    }
    let (target, pixels) = mpsc::channel();
    let EmbeddedWindow {
        mut app,
        events,
        width,
        metrics,
        client,
    } = attach_window(
        options,
        services,
        scale,
        400,
        Target {
            format: PixelFormat::Rgba8888,
            on_frame: Box::new(move |buffer| {
                let _ = target.send(Samples::read(buffer, toolbar_height * scale as usize));
            }),
        },
    );
    let window = Window;
    let wait_for_pixel = |app: &mut Application, label: &str, accept: &dyn Fn(&Samples) -> bool| {
        wait_for_frame(app, &events, &pixels, label, accept);
    };
    let background = [0xf1, 0xf3, 0xf4];
    let wait_for = |app: &mut Application, expected| {
        let above = if toolbar_height == 0 {
            expected
        } else {
            background
        };
        wait_for_pixel(app, "document below toolbar", &|p| {
            p.content == expected && p.top == above
        });
    };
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
        use platform::text_input::{TextInputAction, TextInputMode};
        let ime = &client.commands;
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
                    if let Some(state) = client.state.take() {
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
        let edit_address = |app: &mut Application| {
            tap(app, 120., 26.);
            wait_for_editor(app, "selected address", |s| {
                !s.text.is_empty()
                    && s.selection == (0..s.text.len())
                    && s.mode == TextInputMode::Search
                    && s.action == TextInputAction::Go
            });
            wait_for_pixel(app, "editing outline", &|p| p.field == [0x91, 0xa7, 0xc5]);
        };
        edit_address(&mut app);
        tap(&mut app, 310., 26.); // Clear without losing the editor
        wait_for_editor(&mut app, "cleared address", |s| s.text.is_empty());
        tap(&mut app, 360., 26.); // Cancel restores the permanent address
        wait_for_pixel(&mut app, "steady address", &|p| p.field == [255; 3]);
        edit_address(&mut app);
        let before_navigation = client.cancellations.get();
        ime.send(ImeCommand::CommitText(
            concat!(
                "data:text/html,<style>body{margin:0;background:cyan;height:3000px}",
                "@media(max-height:300px){body{background:yellow}}",
                "div{height:80px;background:magenta}",
                "input{position:relative;top:12px;left:12px;width:170px;height:48px}",
                "section{margin-left:118px;background:lime;height:2920px}",
                "pre{position:relative;top:80px;margin:0;overflow:auto}",
                "code{display:block;width:640px;height:128px}</style>",
                "<body><div><input></div><section><pre><code></code></pre></section>"
            )
            .into(),
        ));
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

        // A pull beyond the root moves the painted magenta band away from
        // the toolbar. The content must settle back without a DOM scroll.
        touch(&mut app, TouchEventType::kStart, 260., 150.);
        for y in [180., 210., 240., 270., 300.] {
            std::thread::sleep(Duration::from_millis(16));
            touch(&mut app, TouchEventType::kMove, 260., y);
        }
        wait_for_pixel(&mut app, "elastic root translation", &|p| {
            p.top == background && p.content != [255, 0, 255] && p.band == [255, 0, 255]
        });
        touch(&mut app, TouchEventType::kEnd, 260., 300.);
        wait_for(&mut app, [255, 0, 255]);

        // Switch from the address editor to a real page editor. Preedit is
        // replaced on commit, and UIKit's ranges include both surrogate units.
        tap(&mut app, 120., 86.);
        wait_for_editor(&mut app, "empty input", |s| s.text.is_empty());
        let resets = client.cancellations.get();
        assert!(
            resets > before_navigation,
            "the address editor was detached"
        );
        ime.send_with_sequence(
            ImeCommand::SetComposition {
                text: "ni".into(),
                selection: Some(2..2),
                spans: Vec::new(),
            },
            1,
        );
        wait_for_editor(&mut app, "marked text", |s| {
            s.ime_sequence == 1 && s.composition == Some(0..2) && s.text == [110, 105]
        });
        ime.send_with_sequence(ImeCommand::CommitText("你".into()), 2);
        ime.send_with_sequence(ImeCommand::CommitText("好🙂".into()), 3);
        wait_for_editor(&mut app, "committed Chinese and emoji", |s| {
            s.ime_sequence == 3
                && s.composition.is_none()
                && s.selection == (4..4)
                && String::from_utf16_lossy(&s.text) == "你好🙂"
        });
        ime.send_with_sequence(ImeCommand::SetSelection(2..4), 4);
        wait_for_editor(&mut app, "selected emoji", |s| {
            s.ime_sequence == 4 && s.selection == (2..4)
        });
        ime.send_with_sequence(
            ImeCommand::ReplaceText {
                range: 2..4,
                text: "呀".into(),
            },
            5,
        );
        wait_for_editor(&mut app, "replaced emoji", |s| {
            s.ime_sequence == 5 && String::from_utf16_lossy(&s.text) == "你好呀"
        });
        ime.send_with_sequence(
            ImeCommand::SetComposition {
                text: "a".into(),
                selection: Some(1..1),
                spans: Vec::new(),
            },
            6,
        );
        ime.send_with_sequence(ImeCommand::FinishComposition, 7);
        wait_for_editor(&mut app, "finished preedit retained once", |s| {
            s.ime_sequence == 7
                && s.composition.is_none()
                && String::from_utf16_lossy(&s.text) == "你好呀a"
        });
        assert_eq!(client.cancellations.get(), resets);
        // Start on a horizontally scrollable code block. Slight lateral
        // motion must not latch it instead of vertically scrolling the page.
        touch(&mut app, TouchEventType::kStart, 180., 300.);
        for step in 1..=5 {
            std::thread::sleep(Duration::from_millis(16));
            let n = f64::from(step);
            touch(
                &mut app,
                TouchEventType::kMove,
                180. - 2. * n,
                300. - 30. * n,
            );
        }
        touch(&mut app, TouchEventType::kEnd, 170., 150.);
        // The web content must scroll past the magenta band without
        // moving the boundary at 52 DIP. The first tap starts editing.
        wait_for(&mut app, [0, 255, 255]);
        edit_address(&mut app);

        // Model the smaller surface supplied while the keyboard is visible.
        // The page changes color at 300 CSS px, below the same toolbar row.
        let mut keyboard = metrics;
        keyboard.pixels.height = 336 * scale;
        app.handle_event(&window, WindowEvent::Resized(keyboard));
        wait_for(&mut app, [255, 255, 0]);
        tap(&mut app, 360., 26.);
        // The keyboard hides after the address field loses focus. A resized
        // content frame alone does not mean the tab picker is available yet.
        wait_for_pixel(&mut app, "address editing ended", &|p| {
            p.content == [255, 255, 0] && p.field == [255; 3]
        });
        app.handle_event(&window, WindowEvent::Resized(metrics));
        wait_for(&mut app, [0, 255, 255]);

        let open_picker = |app: &mut Application| {
            tap(app, 320., 26.);
            wait_for_pixel(app, "tab picker", &|p| {
                p.menu == [255; 3] && p.top == background
            });
        };
        open_picker(&mut app);
        tap(&mut app, 175., 87.); // New tab
        wait_for_pixel(&mut app, "inset search field", &|p| {
            let home = [253, 254, 254];
            let border = [0xe2, 0xe8, 0xef];
            p.content == home
                && p.search == [home, border, border, home]
                && p.field_shadow[0] < background[0]
        });
        tap(&mut app, 135., 200.);
        wait_for_editor(&mut app, "new tab search keyboard", |s| {
            s.mode == TextInputMode::Search && s.action == TextInputAction::Search
        });
        ime.send_with_sequence(
            ImeCommand::SetComposition {
                text: "ni hao".into(),
                selection: Some(6..6),
                spans: Vec::new(),
            },
            8,
        );
        ime.send_with_sequence(ImeCommand::CommitText("你好".into()), 9);
        wait_for_editor(&mut app, "new tab candidate", |s| {
            s.ime_sequence == 9
                && s.composition.is_none()
                && String::from_utf16_lossy(&s.text) == "你好"
        });
        tap(&mut app, 172., 26.);
        wait_for_pixel(&mut app, "empty address field", &|p| {
            p.field == [0x91, 0xa7, 0xc5]
        });
        tap(&mut app, 354., 26.);
        wait_for_pixel(&mut app, "new-tab address", &|p| p.field == [255; 3]);
        open_picker(&mut app);
        tap(&mut app, 175., 131.); // Close tab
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

struct PanWindow {
    native_pan: bool,
    app: Application,
    events: mpsc::Receiver<UserEvent>,
    pixels: mpsc::Receiver<i32>,
    origin: Instant,
    sequence: u32,
}

impl PanWindow {
    fn new(scale: u32, content_height: u32) -> Self {
        // UIKit comparison fixture §17.3. Encode the row in red and locate its
        // lower edge in the final BGRA column, in device pixels. Ignore empty elastic margins.
        let mut address = String::from(
            "data:text/html,<!doctype html><style>body{margin:0}div{height:80px}</style>",
        );
        for red in 32..64 {
            address.push_str(&format!("<div style='background:rgb({red},60,193)'></div>"));
        }
        let options = Options {
            address,
            layout: Some(BrowserLayout::MOBILE),
            touch_zoom: true,
            ..Options::default()
        };
        // Both mobile hosts use this gesture and viewport policy.
        let mut services = platform_system::services();
        services.compositor.bgra_output = true;
        services.compositor.elastic_overscroll_on_root = true;
        services.compositor.raster_inducing_scroll = false;
        services.compositor.painted_overlay_scrollbars = true;
        services.compositor.fluent_scrollbars = false;
        services.input.scroll = platform::ScrollPreferences::mobile();
        let toolbar = BrowserLayout::MOBILE.top_height() as u32;
        let (send, pixels) = mpsc::channel();
        let target = Target {
            format: PixelFormat::Bgra8888,
            on_frame: Box::new(move |buffer| {
                let column = buffer
                    .pixels()
                    .chunks_exact(buffer.row_stride())
                    .skip((scale * toolbar) as usize)
                    .map(|row| row[200].to_ne_bytes());
                let mut last = None;
                for (y, px) in column.enumerate() {
                    if let [193, 60, red @ 32..=63, 255] = px {
                        if last == Some(red - 1) {
                            let _ = send.send(i32::from(red - 32) * 80 * scale as i32 - y as i32);
                            break;
                        }
                        last = Some(red);
                    } else {
                        last = None;
                    }
                }
            }),
        };
        let EmbeddedWindow { app, events, .. } =
            attach_window(options, services, scale, content_height + toolbar, target);
        let mut host = Self {
            native_pan: true,
            app,
            events,
            pixels,
            origin: Instant::now(),
            sequence: 0,
        };
        host.frame("initial row", |px| px == 0);
        host.origin = Instant::now() - Duration::from_millis(16);
        host
    }

    fn frame(&mut self, label: &str, accept: impl Fn(i32) -> bool) -> i32 {
        wait_for_frame(&mut self.app, &self.events, &self.pixels, label, |&px| {
            accept(px)
        })
    }

    fn finish(mut self) {
        self.app.handle_event(&Window, WindowEvent::Exiting);
        self.app.finish().unwrap();
    }

    fn touch(&mut self, kind: input_events::TouchEventType, time: Instant, dy: f64) {
        use input_events::{
            HostPan, InputEvent, Offset, TouchEvent, TouchEventType::*, TouchPoint,
            TouchPointState::*,
        };
        // platform_ios/src/input.rs:25-35,56-67,122-124. Keep one monotonic
        // epoch for raw seconds and Instant, independent of worker latency.
        self.sequence += 1;
        let sample_time = 1_000_000. + (time - self.origin).as_secs_f64();
        let event = TouchEvent {
            r#type: kind,
            timestamp: Some(time),
            sample_time: Some(sample_time),
            unique_touch_event_id: self.sequence,
            touch_start_or_first_touch_move: kind == kStart,
            points: vec![TouchPoint {
                device_id: 0,
                position: Offset {
                    x: 180.,
                    // A distinct raw location catches accidental fallback
                    // to contact deltas instead of the recognizer's pan.
                    y: 300. + dy + if self.native_pan && dy != 0. { 1. } else { 0. },
                },
                state: match kind {
                    kStart => kPressed,
                    kMove => kMoved,
                    kEnd => kReleased,
                    _ => unreachable!(),
                },
                ..Default::default()
            }],
            delivery: Some(input_events::TouchDelivery {
                time: time + Duration::from_millis(2),
                refresh_rate: 60.,
            }),
            pan: self.native_pan.then_some(HostPan {
                translation: [0., dy],
                sample_time,
                recognized: dy != 0.,
                release_velocity: (kind == kEnd && dy != 0.).then_some([0., -1250.]),
                ..Default::default()
            }),
            ..Default::default()
        };
        self.app
            .handle_event(&Window, WindowEvent::Input(InputEvent::Touch(event)));
    }
}

#[test]
fn mobile_host_pan_elastic_pixels_at_three_x() {
    elastic_pixels(true);
}

#[test]
fn mobile_raw_contacts_elastic_pixels_at_three_x() {
    elastic_pixels(false);
}

fn elastic_pixels(native_pan: bool) {
    use input_events::TouchEventType::*;
    // UIKitCore 22G86, 0x13678d4. These land either side of a negative
    // half-pixel. Measure the marker after the entire browser pipeline.
    let mut window = PanWindow::new(3, 726);
    window.native_pan = native_pan;
    window.touch(kStart, window.origin, 0.);
    window.touch(kMove, Instant::now(), 130.);
    window.frame("120pt pull", |px| px == -181);
    window.touch(kMove, Instant::now(), 450.);
    window.frame("440pt pull", |px| px == -545);
    std::thread::sleep(Duration::from_millis(90));
    window.touch(kEnd, Instant::now(), 450.);
    window.frame("return in progress", |px| px > -545 && px < 0);
    window.frame("settled edge", |px| px == 0);
    window.finish();
}

#[test]
fn mobile_host_pan_resumes_flings_and_brakes_in_bgra_frames() {
    drag_fling_and_brake(true);
}

#[test]
fn mobile_raw_contacts_resume_fling_and_brake_in_bgra_frames() {
    drag_fling_and_brake(false);
}

fn drag_fling_and_brake(native_pan: bool) {
    use input_events::TouchEventType::*;
    let mut window = PanWindow::new(2, 348);
    window.native_pan = native_pan;
    let origin = window.origin;
    let ms = Duration::from_millis;
    window.touch(kStart, origin, 0.);
    window.touch(kMove, origin + ms(16), -30.);
    window.frame("first drag past 10pt slop", |px| px == 40);

    // Let demand go idle with the finger still down. Each subsequent move
    // must wake the display and draw without another input or forced redraw.
    let deadline = Instant::now() + Duration::from_secs(3);
    while let Ok(px) = window.pixels.recv_timeout(ms(100)) {
        assert_eq!(px, 40);
        assert!(Instant::now() < deadline, "display did not idle");
    }
    let release = Instant::now();
    for (age, dy, expected) in [
        (56, -50., 80),
        (40, -70., 120),
        (24, -90., 160),
        (8, -110., 200),
    ] {
        window.touch(kMove, release - ms(age), dy);
        window.frame("resumed drag", |px| px == expected);
    }
    window.touch(kEnd, release, -110.);
    let first = window.frame("momentum", |px| px > 200);
    let moving = window.frame("continued momentum", |px| px > first);
    window.touch(kStart, Instant::now(), 0.);
    // Discard callbacks queued before the new contact on a busy worker.
    let moving = window.pixels.try_iter().last().unwrap_or(moving);

    // browser_app/src/display.rs, Message::Redraw (viz/display.cc:1172-1177).
    // Allow a swap in flight, then require fresh output while the finger
    // is held. A stalled display must not count as braking.
    let redraw = |window: &mut PanWindow| {
        window.app.handle_event(&Window, WindowEvent::Redraw);
        window.frame("braked redraw", |_| true)
    };
    redraw(&mut window);
    let stopped = redraw(&mut window);
    assert!(stopped >= moving);
    for _ in 0..4 {
        assert_eq!(redraw(&mut window), stopped, "fling continued under finger");
    }
    window.touch(kEnd, Instant::now(), 0.);
    window.finish();
}
