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
    frames: mpsc::Sender<Samples>,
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
        let sample = |x: usize, y: usize| {
            let pixel = buffer.pixels()[y * buffer.row_stride() + x].to_ne_bytes();
            [pixel[0], pixel[1], pixel[2]]
        };
        let scale = buffer.row_stride() / 390;
        let _ = self.frames.send(Samples {
            top: sample(200, self.content_y.saturating_sub(1)),
            content: sample(200, self.content_y),
            band: sample(260 * scale, self.content_y + 72 * scale),
            menu: sample(200, self.content_y + 34),
            field: sample(200, 7 * scale),
            field_shadow: sample(200, 46 * scale),
            // The new-tab search field is centered at y=200 in this fixture.
            search: [10, 20, 369, 379].map(|x| sample(x * scale, 200 * scale)),
        });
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
    let mut services = platform_system::services();
    if toolbar_height > 0 {
        services.compositor.elastic_overscroll_on_root = true;
        services.compositor.stretch_overscroll = false;
    }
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
    let client = TextInput::default();
    let binding = WindowBinding {
        text_input: Box::new(client.clone()),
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

    let window = Window;
    let wait_for_pixel = |app: &mut Application, label: &str, accept: &dyn Fn(&Samples) -> bool| {
        let until = Instant::now() + Duration::from_secs(12);
        let mut last = None;
        while Instant::now() < until {
            if let Ok(event) = events.recv_timeout(Duration::from_millis(10)) {
                app.handle_event(&window, WindowEvent::Message(event));
            }
            for frame in pixels.try_iter() {
                if accept(&frame) {
                    return;
                }
                last = Some(frame);
            }
        }
        panic!("expected {label}, last pixels {last:?}");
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
        assert!(resets > before_navigation, "the address editor was detached");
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
            ImeCommand::ReplaceText { range: 2..4, text: "呀".into() },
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
            touch(&mut app, TouchEventType::kMove, 180. - 2. * n, 300. - 30. * n);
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
