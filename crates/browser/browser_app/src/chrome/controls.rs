//! Event targeting for the Page-backed toolbar and popup views.
use super::omnibox;
use crate::{
    input_surface_routing::SurfaceRoute,
    page_dom::{chrome_hover_chain, control_id, set_control_highlight},
    page_presentation::Document,
};
use browser::page::Page;
use interaction::input_events::*;
use std::io;

/// The trusted browser document declares rectangular input planes. Publish
/// them with its layout, never by calling into the document from a hit test.
#[derive(Clone, Default)]
pub(crate) struct InputRegions {
    pub window: crate::engine::ChromeInputRegions,
    content: Option<(gfx::RectF, Document)>,
    overlays: Vec<gfx::RectF>,
}

impl InputRegions {
    // Viz hit_test_query.cc:275-283 and render_widget_host_input_event_router.cc:583-625.
    // Take the target and transform from one hit-test snapshot. A Document
    // identifies the producer across successive surface sizes.
    pub fn content_at(&self, point: Offset) -> Option<SurfaceRoute> {
        let (bounds, document) = self.content?;
        let contains = |rect: &gfx::RectF| {
            point.x >= f64::from(rect.x())
                && point.x < f64::from(rect.right())
                && point.y >= f64::from(rect.y())
                && point.y < f64::from(rect.bottom())
        };
        (contains(&bounds) && !self.overlays.iter().any(contains)).then_some(SurfaceRoute {
            document,
            origin: Offset { x: bounds.x().into(), y: bounds.y().into() },
        })
    }
}

// BrowserView::NonClientHitTest (browser_view.cc:4710-4720). Use the
// same connected layout boxes for caption regions and widget targeting.
pub(crate) fn input_regions(
    page: &Page,
    scale: f64,
    binding: Option<(u64, Document)>,
) -> InputRegions {
    let mut regions = InputRegions::default();
    let _lease = page.LeaseLayoutDocument();
    let layout = page.GetLayoutEngine();
    let query = layout.Query();
    let Some(output) = query.Output() else {
        return regions;
    };
    let owner = page.Document();
    let document = owner.GetDocument();
    let mut pending = vec![document.Root()];
    while let Some(index) = pending.pop() {
        let node = document.Node(index);
        pending.extend(node.Children().iter().copied());
        let drag = node.FindAttribute("data-window-drag").is_some();
        let overlay = node.FindAttribute("data-input-overlay").is_some();
        let control = node.IsHTMLElement("input") || node.IsHTMLElement("textarea");
        let producer = binding.filter(|(id, _)| *id == node.Id()).map(|(_, doc)| doc);
        if !drag && !overlay && !control && producer.is_none() {
            continue;
        }
        let Some(layout_node) = output.Node(node.Id()) else { continue };
        let bounds = layout_node.HTMLBoundingClientRectNoLifecycleUpdate(scale as f32);
        if drag {
            regions.window.drag.push(super::DragRegion {
                x: bounds.x().into(),
                y: bounds.y().into(),
                width: bounds.width().into(),
                height: bounds.height().into(),
            });
        }
        if layout_node.VisibleToHitTesting() {
            if control && bounds.width() > 0. && bounds.height() > 0. {
                use platform::text_input::{TextInputMode, TextInputRegion, TextInputTraits};
                if let Some(traits) = TextInputTraits::ForControl(document, index) {
                    if !traits.virtual_keyboard_manual && traits.mode != TextInputMode::None {
                        regions.window.text.push(TextInputRegion {
                            document_token: document.Token(),
                            node_id: node.Id(),
                            bounds: foundation::paint_rect::PaintRect {
                                x: bounds.x().into(),
                                y: bounds.y().into(),
                                width: bounds.width().into(),
                                height: bounds.height().into(),
                            },
                            traits,
                        });
                    }
                }
            }
            if overlay {
                regions.overlays.push(bounds);
            } else if let Some(doc) = producer {
                if node.FindAttribute("native-input").is_some() {
                    regions.content = Some((bounds, doc));
                }
            }
        }
    }
    regions
}

#[derive(Clone)]
pub enum Action {
    Omnibox(Document, omnibox::Action),
    TabPressed(u64),
    TabCloseRequested(u64),
}

#[derive(Default)]
pub struct Controls {
    hovered: Vec<u64>,
    pressed_tab: Option<(MouseButton, u64)>,
    pressed_button: Option<u64>,
    pub omnibox: omnibox::OmniboxView,
    pub contents: Option<std::rc::Rc<super::web_contents::WebContentsElement>>,
    pub panel_events: super::web_contents::PanelEvents,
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
