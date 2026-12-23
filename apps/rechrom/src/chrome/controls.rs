//! Event targeting for the Page-backed toolbar and popup views.
use super::omnibox;
use crate::{
    page_dom::{chrome_hover_chain, control_id, set_hover_class},
    page_presentation::Document,
};
use browser::page::Page;
use interaction::input_events::*;
use std::io;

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
    pub omnibox: omnibox::OmniboxView,
}

impl Controls {
    pub fn dispatch(&mut self, page: &mut Page, input: &InputEvent) -> io::Result<Option<Action>> {
        // Only the toolbar binds an address field. Its element survives all
        // tab strip subtree replacements.
        let address = self.omnibox.field();
        let mut address_hit = false;
        if let (Some(_), InputEvent::Mouse(e)) = (address, input) {
            if matches!(e.r#type, MouseEventType::kDown | MouseEventType::kUp) {
                // Route like a View before dispatch. The text field can lose
                // focus during dispatch, in which case the last event target
                // is the field being blurred, not the tab under the pointer.
                let control = page
                    .HitTestNode(e.position)?
                    .and_then(|node| control_id(page, node));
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
                MouseEventType::kMove => self.hover(page, result.target_node_id)?,
                MouseEventType::kLeave => self.hover(page, None)?,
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

    fn hover(&mut self, page: &mut Page, target: Option<u64>) -> io::Result<()> {
        let next = chrome_hover_chain(page, target);
        if self.hovered != next {
            for id in self.hovered.drain(..) {
                set_hover_class(page, id, false)?;
            }
            for &id in &next {
                set_hover_class(page, id, true)?;
            }
            self.hovered = next;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page_dom::find_id;
    use std::{cell::RefCell, rc::Rc};

    fn toolbar() -> Page {
        let mut tabs = crate::tabs::Tabs::<()>::new();
        tabs.add();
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
            browser::CreatePageHostEnvironment(900, 86),
            None,
            None,
        );
        let settings = crate::interaction_text_settings::current().unwrap();
        page.Apply(browser::page::PageHostInput::InteractionTextSettings {
            editing_behavior: settings.editing_behavior,
            ui_locale: settings.ui_locale,
            smart_insert_delete_enabled: settings.smart_insert_delete_enabled,
        })
        .unwrap();
        let cursor = crate::cursor_screen_info::current();
        page.Apply(browser::page::PageHostInput::SystemCursorSize {
            width_dip: cursor.width_dip as f32,
            height_dip: cursor.height_dip as f32,
        })
        .unwrap();
        page.Open(
            &crate::engine::data_url(&crate::chrome::document(&tabs)),
            16384,
            4096,
        )
        .unwrap();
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
    fn tab_hits_and_address_mouse_selection_use_the_toolbar_page() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                use MouseEventType::{kDown, kMove, kUp};
                let mut page = toolbar();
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
