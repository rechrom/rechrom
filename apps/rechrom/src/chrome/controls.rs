//! Event targeting for the Page-backed toolbar and popup views.
use super::omnibox;
use crate::{
    page_dom::{chrome_hover_chain, control_id, set_control_highlight},
    page_presentation::Document,
};
use browser::page::Page;
use interaction::input_events::*;
use std::io;

/// BrowserView::NonClientHitTest (browser_view.cc:4710-4720) and
/// HorizontalTabStripRegionView::IsPositionInWindowCaption
/// (horizontal_tab_strip_region_view.cc:833-850). Publish only the empty
/// strip above the tabs and the reserved grab handle after the last button.
/// The window thread tests the presented frame in device-independent pixels.
pub(crate) fn drag_regions(page: &Page, scale: f64) -> Vec<super::DragRegion> {
    use super::DragRegion;
    use crate::page_dom::find_id;

    let _lease = page.LeaseLayoutDocument();
    let layout = page.GetLayoutEngine();
    let query = layout.Query();
    let Some(output) = query.Output() else {
        return Vec::new();
    };
    let bounds = |name| {
        let node = output.Node(find_id(page, name)?)?;
        Some(node.HTMLBoundingClientRectNoLifecycleUpdate(scale as f32))
    };
    let (Some(row), Some(search), Some(space)) =
        (bounds("tabrow"), bounds("tabsearch"), bounds("dragspace"))
    else {
        return Vec::new();
    };
    vec![
        DragRegion {
            x: search.x().into(),
            y: row.y().into(),
            width: (row.right() - search.x()).into(),
            height: (space.y() - row.y()).into(),
        },
        DragRegion {
            x: space.x().into(),
            y: space.y().into(),
            width: space.width().into(),
            height: space.height().into(),
        },
    ]
}

#[derive(Clone)]
pub(crate) enum Action {
    Omnibox(Document, omnibox::Action),
    TabPressed(u64),
    TabCloseRequested(u64),
}

#[derive(Default)]
pub(crate) struct Controls {
    hovered: Vec<u64>,
    pressed_tab: Option<(MouseButton, u64)>,
    pressed_button: Option<u64>,
    pub omnibox: omnibox::OmniboxView,
}

impl Controls {
    pub fn dispatch(&mut self, page: &mut Page, input: &InputEvent) -> io::Result<Option<Action>> {
        // Only the toolbar binds an address field. Its element survives all
        // tab strip subtree replacements.
        let address = self.omnibox.field();
        let mut address_hit = false;
        let mut mouse_hit = None;
        if let (Some(_), InputEvent::Mouse(e)) = (address, input) {
            if matches!(e.r#type, MouseEventType::kDown | MouseEventType::kUp) {
                // Route like a View before dispatch. The text field can lose
                // focus during dispatch, in which case the last event target
                // is the field being blurred, not the tab under the pointer.
                mouse_hit = page.HitTestNode(e.position)?;
                let control = mouse_hit.and_then(|node| control_id(page, node));
                address_hit = control.as_deref() == Some("address");
                // The close button owns a primary click. A middle press
                // anywhere inside the tab belongs to the enclosing Tab.
                let tab = control.as_deref().and_then(|name| {
                    let id = match e.button {
                        MouseButton::kMiddle => name
                            .strip_prefix("tab-")
                            .or_else(|| name.strip_prefix("close-")),
                        _ => name.strip_prefix("tab-"),
                    }?;
                    id.parse().ok()
                });
                // chrome/browser/ui/views/tabs/tab.cc:694-741,746-782.
                // A Tab owns its press and release. Do not give these to the
                // editor (in particular, Linux middle-click pastes PRIMARY).
                if e.r#type == MouseEventType::kDown {
                    self.pressed_tab = tab.map(|id| (e.button, id));
                    if let Some(id) = tab {
                        return Ok(
                            (e.button == MouseButton::kPrimary).then_some(Action::TabPressed(id))
                        );
                    }
                } else if let Some((button, id)) = self.pressed_tab.take() {
                    let close =
                        button == MouseButton::kMiddle && e.button == button && tab == Some(id);
                    return Ok(close.then_some(Action::TabCloseRequested(id)));
                }
            }
        }
        let was_focused = address.is_some() && page.FocusedNodeId() == address;
        if let Some(id) = address {
            self.omnibox.before_input(page, id, input)?;
        }
        let result = page.Dispatch(input)?;
        if let InputEvent::Mouse(e) = input {
            match e.r#type {
                MouseEventType::kDown | MouseEventType::kUp if address.is_some() => {
                    self.highlight(page, mouse_hit, e)?;
                }
                MouseEventType::kMove => self.highlight(page, result.target_node_id, e)?,
                MouseEventType::kLeave => self.highlight(page, None, e)?,
                _ => {}
            }
        }
        let Some(id) = address.filter(|_| !result.default_prevented) else {
            return Ok(None);
        };
        let edit = self
            .omnibox
            .after_input(page, id, input, address_hit, was_focused)?;
        Ok(edit.map(|(doc, action)| Action::Omnibox(doc, action)))
    }

    // ui/views/controls/button/button_controller.cc:24-61 and button.cc:494-537.
    // Only the original enabled button can show pressed feedback. Leaving its
    // bounds hides the highlight until re-entry. Page still owns activation.
    fn highlight(
        &mut self,
        page: &mut Page,
        target: Option<u64>,
        e: &MouseEvent,
    ) -> io::Result<()> {
        let next = chrome_hover_chain(page, target);
        let pressed = match e.r#type {
            MouseEventType::kDown if e.button == MouseButton::kPrimary => {
                next.first().copied().filter(|&id| {
                    let owner = page.Document();
                    let doc = owner.GetDocument();
                    doc.FindNodeById(id).is_some_and(|index| {
                        let node = doc.Node(index);
                        node.IsHTMLElement("button") && node.FindAttribute("disabled").is_none()
                    })
                })
            }
            MouseEventType::kUp if e.button == MouseButton::kPrimary => None,
            _ if e.buttons & MouseButton::kPrimary.ButtonsMask() == 0 => None,
            _ => self.pressed_button,
        };
        for &id in &self.hovered {
            if !next.contains(&id) {
                set_control_highlight(page, id, false, false)?;
            }
        }
        for &id in &next {
            let pushed = pressed == Some(id);
            if !self.hovered.contains(&id) || pushed != (self.pressed_button == Some(id)) {
                set_control_highlight(page, id, true, pushed)?;
            }
        }
        self.hovered = next;
        self.pressed_button = pressed;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page_dom::find_id;
    use std::{cell::RefCell, rc::Rc};

    fn toolbar(scale: f64) -> Page {
        let mut tabs = crate::tabs::Tabs::<()>::new();
        tabs.add();
        fixture(scale, &crate::chrome::document(&tabs))
    }

    fn fixture(scale: f64, html: &str) -> Page {
        let mut host = browser::CreatePageHostEnvironment(900, 86);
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
        let settings = platform_desktop::interaction_text_settings::current().unwrap();
        page.Apply(browser::page::PageHostInput::InteractionTextSettings {
            editing_behavior: settings.editing_behavior,
            ui_locale: settings.ui_locale,
            smart_insert_delete_enabled: settings.smart_insert_delete_enabled,
        })
        .unwrap();
        let cursor = platform_desktop::cursor_screen_info::current();
        page.Apply(browser::page::PageHostInput::SystemCursorSize {
            width_dip: cursor.width_dip as f32,
            height_dip: cursor.height_dip as f32,
        })
        .unwrap();
        page.Open(&crate::engine::data_url(html), 16384, 4096).unwrap();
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
    fn window_caption_excludes_tabs_and_toolbar() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                for scale in [1., 1.25, 2.] {
                    let page = toolbar(scale);
                    let regions = drag_regions(&page, scale);
                    let caption = |x, y| regions.iter().any(|r| r.contains(x, y));
                    // Tab search, favicon, title, close, second tab and new tab.
                    for x in [106., 148., 193., 346., 410., 624.] {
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
            renderer_skia::PixelFormat::Rgba8888,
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
                let mut site = fixture(1., concat!(
                    "<!doctype html><head><link rel='shortcut icon' href='data:image/png;base64,",
                    "iVBORw0KGgoAAAANSUhEUgAAACAAAAAgCAYAAABzenr0AAAAL0lEQVR4nO3OMQEAMAyAMDb/nlsZ",
                    "fYIB8mqmw/7lHAAAAAAAAAAAAAAAAAAAoGoBLuUCPh2ERB4AAAAASUVORK5CYII='></head>",
                ));
                let mut handler = crate::favicon::FaviconHandler::default();
                let viewport = crate::engine::Viewport { width: 900, height: 86, scale: 1. };
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
                let bitmap = loop {
                    if let Some(result) = handler.update(&site, viewport) {
                        break result.expect("main document icon");
                    }
                    assert!(std::time::Instant::now() < deadline, "icon download timed out");
                    site.RunTask().unwrap();
                };
                assert_eq!((bitmap.width, bitmap.height), (16, 16));
                let mut page = toolbar(1.);
                let source = crate::chrome::TabIcon::source(0);
                page.SetEmbeddedImage(&source, &bitmap).unwrap();
                let target = find_id(&page, "favicon-1").unwrap();
                page.ApplyDOMMutation(dom::dom_mutation::DOMMutation {
                    mutation_type: dom::dom_mutation::DOMMutationType::kSetInnerHTML,
                    target_node_id: target,
                    value: crate::chrome::TabIcon::Site(bitmap).html(0),
                    ..Default::default()
                }).unwrap();
                let pixels = paint_toolbar(&mut page, 1);
                for y in 15..31 {
                    for x in 140..156 {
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
                        pixels[row + 402 * scale..row + 500 * scale]
                            .iter()
                            .any(|pixel| pixel.to_ne_bytes()[0] < 165)
                    });
                    let top = ink.next().expect("title must paint");
                    let bottom = ink.next_back().unwrap() + 1;
                    let center = (top + bottom) as f64 / (2 * scale) as f64;
                    // The 34 DIP content band starts at y=6. Allow half a physical pixel.
                    assert!((center - 23.).abs() <= 0.5 / scale as f64, "{top}..{bottom} at {scale}x");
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
                use MouseEventType::{kDown, kLeave, kMove, kUp};
                let mut page = toolbar(1.);
                let mut controls = Controls::default();
                let address = find_id(&page, "address").unwrap();
                let state = omnibox::OmniboxState::default().presentation((2, 1), "about:home");
                controls.omnibox.show(&mut page, address, &state).unwrap();
                let back = find_id(&page, "back").unwrap();
                page.ApplyDOMMutation(dom::dom_mutation::DOMMutation {
                    mutation_type: dom::dom_mutation::DOMMutationType::kSetAttribute,
                    target_node_id: back,
                    name: "disabled".into(),
                    ..Default::default()
                })
                .unwrap();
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
                let mut controls = Controls::default();
                let id = find_id(&page, "address").unwrap();
                let url = "https://example.test/path";
                let state = omnibox::OmniboxState::default().presentation((2, 1), url);
                controls.omnibox.show(&mut page, id, &state).unwrap();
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
                for x in [148., 193.] {
                    assert!(matches!(
                        controls.dispatch(&mut page, &mouse(kDown, x, 23.)).unwrap(),
                        Some(Action::TabPressed(1))
                    ));
                    controls.dispatch(&mut page, &mouse(kUp, x, 23.)).unwrap();
                }
                assert!(controls
                    .dispatch(&mut page, &mouse(kDown, 346., 23.))
                    .unwrap()
                    .is_none());
                controls
                    .dispatch(&mut page, &mouse(kUp, 346., 23.))
                    .unwrap();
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
                        .dispatch(&mut page, &mouse(kDown, 148., 23.))
                        .unwrap(),
                    Some(Action::TabPressed(1))
                ));
                controls
                    .dispatch(&mut page, &mouse(kUp, 148., 23.))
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
                for (x, should_close) in [(386., false), (193., true), (346., true)] {
                    assert!(controls
                        .dispatch(&mut page, &middle(kDown, 148.))
                        .unwrap()
                        .is_none());
                    let result = controls.dispatch(&mut page, &middle(kUp, x)).unwrap();
                    assert_eq!(
                        matches!(result, Some(Action::TabCloseRequested(1))),
                        should_close
                    );
                }
                controls.omnibox.blur(&mut page, id).unwrap();
                assert!(range(&page).is_empty());
                controls.omnibox.focus_all(&mut page, id).unwrap();
                controls
                    .dispatch(&mut page, &mouse(kDown, 190., 63.))
                    .unwrap();
                controls
                    .dispatch(&mut page, &mouse(kUp, 190., 63.))
                    .unwrap();
                assert!(range(&page).is_empty());
                controls.omnibox.blur(&mut page, id).unwrap();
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
                controls.omnibox.blur(&mut page, id).unwrap();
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
}
