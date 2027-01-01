use super::*;
use super::tab_strip::TabIcon;
use crate::controller::{
    browser_ui::{
        data_url,
        controls::{input_regions, Action, Controls},
        omnibox::{OmniboxState, Update},
        web_contents::Target,
    },
    viewport::Viewport,
    favicon::FaviconHandler,
    page_dom::find_id,
};
use browser::page::Page;
use interaction::input_events::*;
use std::{cell::RefCell, rc::Rc};

struct Toolbar {
    controls: Controls,
    actions: std::sync::mpsc::Receiver<Action>,
}

impl Toolbar {
    fn bind(page: &mut Page) -> Self {
        use crate::controller::page::{Event, EventSink};
        let mut controls = Controls::default();
        let (sender, actions) = std::sync::mpsc::channel();
        let events: EventSink = std::sync::Arc::new(move |_, event| {
            if let Event::BrowserUI(action) = event {
                sender.send(action).unwrap();
            }
        });
        let target = Target { page_id: crate::PageId::new(), document: (2, 1), loading: false };
        assert!(controls.bind(page, target, None, &events).unwrap());
        Self { controls, actions }
    }

    fn address(&self, page: &mut Page, update: Update) {
        assert!(self.controls.update_address(page, &update).unwrap());
    }

    fn dispatch(&self, page: &mut Page, input: &InputEvent) -> std::io::Result<Option<Action>> {
        page.Apply(browser::page::PageHostInput::FrameInput(
            input.clone(), std::time::Instant::now(), 1,
        ))?;
        page.TakeDispatchedFrameInputs();
        Ok(self.actions.try_iter().last())
    }
}

fn toolbar(scale: f64) -> Page {
    let mut tabs = Tabs::<()>::new();
    tabs.add();
    fixture(scale, &BrowserView::new(BrowserLayout::DESKTOP, &tabs).document())
}

fn fixture(scale: f64, html: &str) -> Page {
    fixture_at(900, 86, scale, html)
}

fn fixture_at(width: u32, height: u32, scale: f64, html: &str) -> Page {
    let mut host = browser::CreatePageHostEnvironment(width, height);
    host.environment.device_pixel_ratio = scale;
    host.environment.layout_zoom_factor = scale;
    let mut page = Page::Create(
        Rc::new(RefCell::new(
            loader::network::DefaultURLLoader::new(Default::default()).unwrap(),
        )),
        Rc::new(RefCell::new(
            image_decoders::skia_image_decoder::SkiaImageDecoder,
        )),
        Rc::new(RefCell::new(browser::CreateSVGImageDecoder(
            &browser::CreateLayoutRegistry(),
        ))),
        host,
        None,
        None,
    );
    // A standalone widget supplies explicit input settings before dispatch.
    page.Apply(browser::page::PageHostInput::InteractionTextSettings {
        editing_behavior: interaction::embedder::editing::EditingBehaviorType::Unix,
        ui_locale: std::ffi::CString::new("en-US").unwrap(),
        smart_insert_delete_enabled: false,
    })
    .unwrap();
    page.Apply(browser::page::PageHostInput::SystemCursorSize {
        width_dip: 0.0,
        height_dip: 0.0,
    })
    .unwrap();
    page.Open(&data_url(html), 16384, 4096).unwrap();
    // BrowserView can activate a new-tab toolbar before the first
    // navigation commits. The new frame must dispatch focus on attach.
    page.Apply(browser::page::PageHostInput::Active(true))
        .unwrap();
    for _ in 0..100 {
        page.RunTask().unwrap();
        if page.HasPresentedFrame() && !page.IsLoading() {
            break;
        }
    }
    assert!(page.HasPresentedFrame());
    page
}

#[test]
fn embedded_viewport_uses_the_untransformed_layout_box_before_any_surface() {
    use crate::controller::browser_ui::web_contents::WebContentsElement;

    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let html = r#"<!doctype html>
                <web-contents id="content"
                    style="display:block;width:124px;height:48px;transform:scale(.5)">
                </web-contents>
                <web-contents id="preview-1" style="display:block;width:80px;height:20px">
                </web-contents>"#;
            for scale in [1., 1.25, 2.] {
                let page = fixture(scale, html);
                assert_eq!(
                    WebContentsElement::geometry(&page, scale).map(|g| g.viewport),
                    Some(Viewport::for_content(124, 48, scale, 0))
                );
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn native_input_regions_follow_the_bound_box_and_foreground_controls() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let html = r#"<!doctype html><style>
                web-contents, div { position:absolute; left:10px; top:4px;
                    width:120px; height:32px; display:block }
                div { left:60px; width:40px }
                #passive { left:10px; pointer-events:none }
                </style>
                <web-contents id="content" native-input></web-contents>
                <web-contents id="preview" style="pointer-events:none"></web-contents>
                <div data-input-overlay></div>
                <div data-input-overlay id="passive"></div>"#;
            for scale in [1., 1.25, 2.] {
                let mut page = fixture(scale, html);
                let id = find_id(&page, "content").unwrap();
                let route = crate::controller::routing::SurfaceRoute {
                    document: (7, 2),
                    origin: Offset { x: 10., y: 4. },
                };
                let regions = input_regions(&page, scale, Some((id, route.document)));
                for x in [5., 15., 50., 75., 110., 135.] {
                    let point = Offset { x, y: 16. };
                    let hit = page.HitTestNode(point).unwrap();
                    assert_eq!(regions.content_at(point), (hit == Some(id)).then_some(route));
                }
                assert_eq!(regions.content_at(Offset { x: 15., y: 16. }), Some(route));
                assert_eq!(regions.content_at(Offset { x: 75., y: 16. }), None);
                assert_eq!(regions.content_at(Offset { x: 130., y: 16. }), None);
                let preview = find_id(&page, "preview").unwrap();
                let unbound = input_regions(&page, scale, Some((preview, route.document)));
                assert_eq!(unbound.content_at(Offset { x: 15., y: 16. }), None);
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn long_menus_scroll_inside_the_controls_document() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let mut tabs = Tabs::<()>::new();
            for _ in 0..8 {
                tabs.add_background();
            }
            for (layout, kind) in [
                (BrowserLayout::MOBILE_TOP, MenuKind::Tabs),
                (BrowserLayout::MOBILE, MenuKind::Browser),
            ] {
                let view = BrowserView::new(layout, &tabs);
                let menu = view.menu(kind, &tabs).html();
                let html = view.document().replace(
                    r#"<div id="panel"></div>"#,
                    &format!(r#"<div id="panel">{menu}</div>"#),
                );
                // Measure the settled menu without the bottom bar opening animation.
                let html = html.replace("</style>", "#panel .bubble{animation:none}</style>");
                let mut page = fixture_at(260, 190, 1., &html);
                let panel = page.Query().ElementById("actions", None).unwrap();
                let (_, bounds, visible) = page.Query().ElementBox(panel, 1.).unwrap();
                assert!(visible && bounds.x() >= 8. && bounds.right() <= 252.);
                assert!(bounds.y() >= layout.top_height() as f32);
                assert!(bounds.bottom() <= if layout.navigation.at_bottom { 126. } else { 190. });
                let point = Offset { x: 80., y: f64::from(bounds.y()) + 32. };
                let regions = input_regions(&page, 1., None);
                assert!(regions.overlay_at(point));
                assert_eq!(regions.overlay_at(Offset { x: 3., y: point.y }), layout.navigation.at_bottom);
                // Commit the scroll tree before sending input to the test presenter.
                page.PaintInto(
                    260, 190, 1., &mut vec![0; 260 * 190],
                    platform::host::output::PixelFormat::Rgba8888, 260,
                ).unwrap();
                let first = page.HitTestNode(point).unwrap().unwrap();
                for (phase, y) in [(WheelPhase::kBegan, 250.), (WheelPhase::kEnded, 0.)] {
                    page.Dispatch(&InputEvent::Wheel(WheelEvent {
                        phase,
                        position: point,
                        delta: Offset { x: 0., y },
                        delta_units: ScrollGranularity::kScrollByPrecisePixel,
                        ..Default::default()
                    })).unwrap();
                }
                assert_ne!(page.HitTestNode(point).unwrap().unwrap(), first);
                assert_eq!(page.Query().ElementBox(panel, 1.).unwrap().1, bounds);
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn window_caption_excludes_tabs_and_toolbar() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            for scale in [1., 1.25, 2.] {
                let page = toolbar(scale);
                let regions = input_regions(&page, scale, None).drag;
                let caption = |x, y| regions.iter().any(|r| r.contains(x, y));
                // Favicon, title, close, second tab and new tab.
                for x in [28., 73., 226., 290., 504.] {
                    assert!(!caption(x, 23.), "control at {x}, scale {scale}");
                }
                for x in [23., 59., 95., 134., 225., 877.] {
                    assert!(!caption(x, 63.), "navigation at {x}, scale {scale}");
                }
                assert!(caption(190., 3.));
                assert!(caption(700., 23.));
                assert!(!caption(700., 40.));
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

fn paint_toolbar(page: &mut Page, scale: usize) -> Vec<u32> {
    for _ in 0..4 {
        page.RunTask().unwrap();
    }
    let (width, height) = (900 * scale, 86 * scale);
    let mut pixels = vec![0; width * height];
    page.PaintArtifactInto(
        &page.CurrentPaintArtifact().unwrap(),
        width as u32,
        height as u32,
        scale as f64,
        &mut pixels,
        platform::host::output::PixelFormat::Rgba8888,
        width,
    )
    .unwrap();
    pixels
}

#[test]
fn site_favicon_paints_the_entire_slot_after_downsampling() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            // A solid blue 32x32 PNG. The 1x tab must have no white stripes.
            let mut site = fixture(
                1.,
                concat!(
                    "<!doctype html><head><link rel='shortcut icon' href='data:image/png;base64,",
                    "iVBORw0KGgoAAAANSUhEUgAAACAAAAAgCAYAAABzenr0AAAAL0lEQVR4nO3OMQEAMAyAMDb/nlsZ",
                    "fYIB8mqmw/7lHAAAAAAAAAAAAAAAAAAAoGoBLuUCPh2ERB4AAAAASUVORK5CYII='></head>",
                ),
            );
            let mut handler = FaviconHandler::default();
            let viewport = Viewport {
                toolbar_height: 0,
                toolbar_at_bottom: false,
                width: 900,
                height: 86,
                scale: 1.,
            };
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            let bitmap = loop {
                if let Some(result) = handler.update(&site, viewport) {
                    break result.expect("main document icon");
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "icon download timed out"
                );
                site.RunTask().unwrap();
            };
            assert_eq!((bitmap.width, bitmap.height), (16, 16));
            let mut page = toolbar(1.);
            let source = TabIcon::source(0);
            page.Apply(browser::page::PageHostInput::EmbeddedImage(&source, &bitmap)).unwrap();
            let target = find_id(&page, "favicon-1").unwrap();
            let icon = TabIcon::Site(bitmap);
            for (name, value) in [("style", icon.style(0).unwrap()), ("class", icon.class().into())] {
                page.ApplyDOMMutation(dom::dom_mutation::DOMMutation {
                    mutation_type: dom::dom_mutation::DOMMutationType::kSetAttribute,
                    target_node_id: target,
                    name: name.into(),
                    value,
                    ..Default::default()
                })
                .unwrap();
            }
            let pixels = paint_toolbar(&mut page, 1);
            for y in 15..31 {
                for x in 20..36 {
                    let [r, g, b, _] = pixels[y * 900 + x].to_ne_bytes();
                    assert!(r < 8 && g < 8 && b > 247, "pixel ({x}, {y}) = {r} {g} {b}");
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn updated_title_centers_cap_height_with_the_icon_and_close_button() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            for scale in [1, 2] {
                let mut page = toolbar(scale as f64);
                let title = find_id(&page, "title-2").unwrap();
                page.ApplyDOMMutation(dom::dom_mutation::DOMMutation {
                    mutation_type: dom::dom_mutation::DOMMutationType::kSetTextContent,
                    target_node_id: title,
                    value: "HHHH".into(),
                    ..Default::default()
                })
                .unwrap();
                // Only sample the active label, between favicon and close.
                // H has flat cap and baseline edges without descenders.
                let pixels = paint_toolbar(&mut page, scale);
                let mut ink = (6 * scale..40 * scale).filter(|y| {
                    let row = y * 900 * scale;
                    pixels[row + 282 * scale..row + 380 * scale]
                        .iter()
                        .any(|pixel| pixel.to_ne_bytes()[0] < 165)
                });
                let top = ink.next().expect("title must paint");
                let bottom = ink.next_back().unwrap() + 1;
                let center = (top + bottom) as f64 / (2 * scale) as f64;
                // The 34 DIP content band starts at y=6. Allow half a physical pixel.
                assert!(
                    (center - 23.).abs() <= 0.5 / scale as f64,
                    "{top}..{bottom} at {scale}x"
                );
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn navigation_button_feedback_tracks_the_original_press() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            use navigation_history::{FrameLoadType, HistoryItemOwner};
            use MouseEventType::{kDown, kLeave, kMove, kUp};

            // Return to the first entry. Back must be disabled and Forward
            // enabled on the first frame, before any incremental changes.
            let mut tabs = Tabs::<()>::new();
            let contents = tabs.active.fixture();
            for url in ["https://first.test/", "https://second.test/"] {
                let item = HistoryItemOwner::Create();
                item.SetURL(url.into());
                contents.commit_history(item.Snapshot(), FrameLoadType::Standard);
            }
            let first = contents.history()[0].clone();
            contents.commit_history(first, FrameLoadType::BackForward);
            let mut page = fixture(1., &BrowserView::new(BrowserLayout::DESKTOP, &tabs).document());
            let controls = Toolbar::bind(&mut page);
            let state = tabs
                .active
                .omnibox
                .presentation((tabs.active.id, 1), "https://first.test/");
            controls.address(&mut page, Update::Show(state));
            let mut sample = |kind, x, buttons| {
                let input = InputEvent::Mouse(MouseEvent {
                    r#type: kind,
                    position: Offset { x, y: 63. },
                    button: if matches!(kind, kDown | kUp) {
                        MouseButton::kPrimary
                    } else {
                        MouseButton::kNone
                    },
                    buttons,
                    ..Default::default()
                });
                controls.dispatch(&mut page, &input).unwrap();
                let pixels = paint_toolbar(&mut page, 1);
                // Sample inside each button, above the SVG icon.
                [23, 59, 95].map(|x| pixels[51 * 900 + x])
            };
            let hover = sample(kMove, 95., 0)[2];
            let pressed = sample(kDown, 95., 1)[2];
            assert_ne!(pressed, hover);
            let outside = sample(kMove, 59., 1);
            assert_ne!(outside[2], pressed);
            assert_ne!(outside[1], pressed);
            assert_eq!(sample(kMove, 95., 1)[2], pressed);
            assert_eq!(sample(kUp, 95., 0)[2], hover);
            assert_eq!(sample(kDown, 59., 1)[1], pressed);
            assert_ne!(sample(kLeave, -1., 0)[1], pressed);
            assert_eq!(sample(kMove, 59., 0)[1], hover);
            let disabled = sample(kMove, 23., 0)[0];
            assert_eq!(sample(kDown, 23., 1)[0], disabled);
            assert_ne!(disabled, pressed);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn tab_hits_and_address_mouse_selection_use_the_toolbar_page() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            use MouseEventType::{kDown, kMove, kUp};
            let mut page = toolbar(1.);
            let controls = Toolbar::bind(&mut page);
            let id = find_id(&page, "address").unwrap();
            let url = "https://example.test/path";
            let state = OmniboxState::default().presentation((2, 1), url);
            controls.address(&mut page, Update::Show(state));
            let mouse = |kind, x, y| {
                InputEvent::Mouse(MouseEvent {
                    r#type: kind,
                    position: Offset { x, y },
                    button: if kind == kMove {
                        MouseButton::kNone
                    } else {
                        MouseButton::kPrimary
                    },
                    buttons: if kind == kUp { 0 } else { 1 },
                    click_count: 1,
                    ..Default::default()
                })
            };
            // The globe SVG and title both target the inactive first tab.
            for x in [28., 73.] {
                assert!(matches!(
                    controls.dispatch(&mut page, &mouse(kDown, x, 23.)).unwrap(),
                    Some(Action::ActivateTab(1))
                ));
                assert!(controls.dispatch(&mut page, &mouse(kUp, x, 23.)).unwrap().is_none());
            }
            assert!(controls
                .dispatch(&mut page, &mouse(kDown, 226., 23.))
                .unwrap()
                .is_none());
            assert!(matches!(
                controls.dispatch(&mut page, &mouse(kUp, 226., 23.)).unwrap(),
                Some(Action::CloseTab(1))
            ));
            let range = |page: &Page| {
                let s = page.TextControlSelection(id).unwrap();
                s.start..s.end
            };
            controls
                .dispatch(&mut page, &mouse(kDown, 190., 63.))
                .unwrap();
            assert!(range(&page).is_empty());
            controls
                .dispatch(&mut page, &mouse(kUp, 190., 63.))
                .unwrap();
            assert_eq!(range(&page), 0..url.len());
            // A focus change inside Dispatch must not turn a tab press
            // into an address hit, or consume the saved text selection.
            assert!(matches!(
                controls
                    .dispatch(&mut page, &mouse(kDown, 28., 23.))
                    .unwrap(),
                Some(Action::ActivateTab(1))
            ));
            controls
                .dispatch(&mut page, &mouse(kUp, 28., 23.))
                .unwrap();
            assert_eq!(range(&page), 0..url.len());
            let middle = |kind, x| {
                let InputEvent::Mouse(mut e) = mouse(kind, x, 23.) else {
                    unreachable!()
                };
                e.button = MouseButton::kMiddle;
                e.buttons = if kind == kUp {
                    0
                } else {
                    e.button.ButtonsMask()
                };
                InputEvent::Mouse(e)
            };
            for (x, should_close) in [(266., false), (73., true), (226., true)] {
                assert!(controls
                    .dispatch(&mut page, &middle(kDown, 28.))
                    .unwrap()
                    .is_none());
                let result = controls.dispatch(&mut page, &middle(kUp, x)).unwrap();
                assert_eq!(
                    matches!(result, Some(Action::CloseTab(1))),
                    should_close
                );
            }
            controls.address(&mut page, Update::Blur);
            assert!(range(&page).is_empty());
            controls.address(&mut page, Update::FocusAll);
            controls
                .dispatch(&mut page, &mouse(kDown, 190., 63.))
                .unwrap();
            controls
                .dispatch(&mut page, &mouse(kUp, 190., 63.))
                .unwrap();
            assert!(range(&page).is_empty());
            controls.address(&mut page, Update::Blur);
            controls
                .dispatch(&mut page, &mouse(kDown, 185., 63.))
                .unwrap();
            controls
                .dispatch(&mut page, &mouse(kMove, 244., 63.))
                .unwrap();
            controls
                .dispatch(&mut page, &mouse(kUp, 244., 63.))
                .unwrap();
            assert!(!range(&page).is_empty() && range(&page).len() < url.len());
            // Typing before mouse-up replaces the URL exactly once
            // (omnibox_view_views_unittest.cc:982-992).
            controls.address(&mut page, Update::Blur);
            controls
                .dispatch(&mut page, &mouse(kDown, 192., 63.))
                .unwrap();
            controls
                .dispatch(
                    &mut page,
                    &InputEvent::TextInput(TextInputEvent {
                        text: "a".into(),
                        ..Default::default()
                    }),
                )
                .unwrap();
            controls
                .dispatch(&mut page, &mouse(kUp, 192., 63.))
                .unwrap();
            assert_eq!(page.TextInputState().unwrap().text, [b'a' as u16]);
            assert_eq!(range(&page), 1..1);
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn address_script_preserves_document_and_ime_ownership() {
    use crate::controller::browser_ui::{omnibox::Action as Edit, web_contents::Command};
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let mut page = toolbar(1.);
            let controls = Toolbar::bind(&mut page);
            let mut model = OmniboxState::default();
            model.focus_all();
            controls.address(&mut page, Update::Show(model.presentation((2, 1), "https://a.test/")));
            assert!(controls.actions.try_recv().is_err());
            let text = InputEvent::TextInput(TextInputEvent {
                text: "a🙂b".into(),
                ..Default::default()
            });
            assert!(matches!(
                controls.dispatch(&mut page, &text).unwrap(),
                Some(Action::Omnibox((2, 1), Edit::Changed(value, range)))
                    if value == "a🙂b" && range.start == 4 && range.end == 4
            ));
            let key = |key: &str, code| InputEvent::Key(KeyEvent {
                key: key.into(),
                code: DomCodeForKey(key),
                key_code: code,
                ..Default::default()
            });
            for name in ["Enter", "Escape"] {
                assert!(controls.dispatch(&mut page, &key(name, 229)).unwrap().is_none());
            }
            assert!(matches!(
                controls.dispatch(&mut page, &key("Enter", 13)).unwrap(),
                Some(Action::WebContents((2, 1), Command::Navigate(url)))
                    if url == crate::controller::browser_ui::omnibox::destination_for_input("a🙂b".into())
            ));
            controls.address(&mut page, Update::Show(model.presentation((3, 7), "https://b.test/")));
            assert!(matches!(
                controls.dispatch(&mut page, &key("Escape", 27)).unwrap(),
                Some(Action::Omnibox((3, 7), Edit::Revert))
            ));
            controls.address(&mut page, Update::Blur);
            assert!(controls.actions.try_recv().is_err());
        })
        .unwrap()
        .join()
        .unwrap();
}
