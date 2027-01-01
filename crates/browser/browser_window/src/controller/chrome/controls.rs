//! Document-side state of the browser controls, their input and layout.
use super::{
    browser_host, omnibox,
    web_contents::{self, Geometry, MountLayout, WebContentsElement},
};
use crate::controller::{
    routing::SurfaceRoute,
    page::{Event, EventSink, Patch},
    page_dom::{control_id, find_web_contents},
    viewport::{ResizeRequest, Viewport},
    views::{MenuKind, Panel},
    page_presentation::Document,
};
use browser::page::Page;
use interaction::input_events::*;
use std::{io, ops::ControlFlow, rc::Rc, sync::Arc};

/// The trusted browser document declares rectangular input planes. Publish
/// them with its layout, never by calling into the document from a hit test.
#[derive(Clone, Default)]
pub(crate) struct InputRegions {
    pub drag: Vec<super::DragRegion>,
    content: Option<(gfx::RectF, Document)>,
    overlays: Vec<gfx::RectF>,
}

impl InputRegions {
    // Viz hit_test_query.cc:275-283 and render_widget_host_input_event_router.cc:583-625.
    // Take the target and transform from one hit-test snapshot. A Document
    // identifies the producer across successive surface sizes.
    pub fn content_at(&self, point: Offset) -> Option<SurfaceRoute> {
        let (bounds, document) = self.content?;
        (contains(&bounds, point) && !self.overlay_at(point)).then_some(SurfaceRoute {
            document,
            origin: Offset { x: bounds.x().into(), y: bounds.y().into() },
        })
    }

    pub fn overlay_at(&self, point: Offset) -> bool {
        self.overlays.iter().any(|rect| contains(rect, point))
    }
}

fn contains(rect: &gfx::RectF, point: Offset) -> bool {
    point.x >= f64::from(rect.x()) && point.x < f64::from(rect.right())
        && point.y >= f64::from(rect.y()) && point.y < f64::from(rect.bottom())
}

// BrowserView::NonClientHitTest (browser_view.cc:4710-4720). Use the
// same connected layout boxes for caption regions and widget targeting.
pub(crate) fn input_regions(
    page: &Page,
    scale: f64,
    binding: Option<(u64, Document)>,
) -> InputRegions {
    let mut regions = InputRegions::default();
    page.Query().VisitElementBoxes(scale, |node| {
        let drag = node.Attribute("data-window-drag").is_some();
        let overlay = node.Attribute("data-input-overlay").is_some();
        let producer = binding.filter(|(id, _)| *id == node.Id()).map(|(_, doc)| doc);
        if !drag && !overlay && producer.is_none() {
            return None;
        }
        let content = producer.filter(|_| node.Attribute("native-input").is_some());
        Some((drag, overlay, content))
    }, |(drag, overlay, producer), bounds, visible| {
        if drag {
            regions.drag.push(super::DragRegion {
                x: bounds.x().into(),
                y: bounds.y().into(),
                width: bounds.width().into(),
                height: bounds.height().into(),
            });
        }
        if visible {
            if overlay {
                regions.overlays.push(bounds);
            } else if let Some(doc) = producer {
                regions.content = Some((bounds, doc));
            }
        }
    });
    regions
}

#[derive(Clone)]
pub enum Action {
    WebContents(Document, web_contents::Command),
    Omnibox(Document, omnibox::Action),
    FocusAddress,
    ClearAddress,
    CancelEdit,
    Menu(MenuKind),
    Dismiss,
    NewTab,
    CloseActiveTab,
    #[cfg(feature = "devtools-panel")]
    ToggleDevTools,
    TabPressed(u64),
    TabCloseRequested(u64),
}

#[derive(Default)]
pub struct Controls {
    pressed_tab: Option<(MouseButton, u64)>,
    address_hit: bool,
    was_focused: bool,
    pub omnibox: omnibox::OmniboxView,
    contents: Option<Rc<WebContentsElement>>,
    messages: Vec<browser_host::Input>,
    resize: Option<ResizeRequest>,
    content: Option<Geometry>,
    mounts: Vec<MountLayout>,
}

impl Controls {
    pub fn bind(
        &mut self,
        page: &mut Page,
        target: web_contents::Target,
        binding: Option<(Document, viz::adapter::SurfaceId)>,
        events: &EventSink,
    ) -> io::Result<bool> {
        let contents = match &self.contents {
            Some(contents) => contents,
            None => {
                let Some(node) = find_web_contents(page, "content") else { return Ok(false) };
                self.contents.insert(WebContentsElement::install(page, node, target, events.clone())?)
            }
        };
        contents.update(page, target, binding)
    }

    pub fn panel_changed(&self, model: Arc<Panel>) -> Option<Vec<Patch>> {
        self.contents.as_ref()?.panel_changed(model)
    }

    // The host can post before parsing reaches the script. Deliver in order
    // after binding, without forcing a layout or paint.
    pub fn post(&mut self, input: browser_host::Input) {
        self.messages.push(input);
    }

    pub fn dispatch_pending(&mut self) {
        if let Some(contents) = &self.contents {
            contents.dispatch_pending(&mut self.messages);
        }
    }

    pub fn resized(&mut self, request: ResizeRequest) {
        self.resize = Some(request);
    }

    /// Layout can produce the first embedding box without a compositor commit.
    /// A new root revision also needs a matching scene even if no boxes moved.
    pub fn layout(&mut self, page: &Page, viewport: Viewport, publish: bool) -> Option<Event> {
        let content = WebContentsElement::geometry(page, viewport.scale);
        let mounts = WebContentsElement::mounts(page, viewport.scale);
        if !publish && self.resize.is_none() && self.content == content && self.mounts == mounts {
            return None;
        }
        self.content = content;
        self.mounts.clone_from(&mounts);
        let binding = self.contents.as_ref().and_then(|c| c.input_binding());
        Some(Event::BrowserLayout {
            viewport,
            content,
            mounts,
            regions: input_regions(page, viewport.scale, binding),
            resize: self.resize.take(),
        })
    }

    /// Resolve toolbar shortcuts and tab-strip presses. The Page owns
    /// event ordering, coalescing, default actions and the DOM target.
    pub fn before_input(
        &mut self,
        page: &mut Page,
        input: &mut InputEvent,
    ) -> io::Result<ControlFlow<Option<Action>>> {
        if let (Some(contents), InputEvent::Key(key)) = (&self.contents, &*input) {
            if key.r#type == KeyEventType::kDown {
                if let Some(target_node_id) = contents.menu_focus(page, key) {
                    *input = InputEvent::Focus(FocusEvent { target_node_id, ..Default::default() });
                    return Ok(ControlFlow::Continue(()));
                }
            }
        }
        let Some(id) = self.omnibox.field() else {
            return Ok(ControlFlow::Continue(()));
        };
        if let InputEvent::Mouse(e) = &*input {
            if matches!(e.r#type, MouseEventType::kDown | MouseEventType::kUp) {
                // A press can blur the field. Remember its hit before dispatch.
                let control = page.HitTestNode(e.position)?.and_then(|node| control_id(page, node));
                self.address_hit = control.as_deref() == Some("address");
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
                        return Ok(ControlFlow::Break(
                            (e.button == MouseButton::kPrimary).then_some(Action::TabPressed(id)),
                        ));
                    }
                } else if let Some((button, id)) = self.pressed_tab.take() {
                    let close =
                        button == MouseButton::kMiddle && e.button == button && tab == Some(id);
                    return Ok(ControlFlow::Break(close.then_some(Action::TabCloseRequested(id))));
                }
            }
        }
        self.was_focused = page.FocusedNodeId() == Some(id);
        self.omnibox.before_input(page, id, input)?;
        Ok(ControlFlow::Continue(()))
    }

    /// Observe the events the Page actually delivered, including a queued
    /// drag move flushed by mouse-up before the address selection is read.
    pub fn did_dispatch(
        &mut self,
        page: &mut Page,
        input: &InputEvent,
        default_prevented: bool,
    ) -> io::Result<Option<Action>> {
        let Some(id) = self.omnibox.field() else { return Ok(None) };
        if default_prevented || !matches!(input,
            InputEvent::Mouse(_) | InputEvent::Key(_) | InputEvent::TextInput(_) | InputEvent::Composition(_)
        ) {
            return Ok(None);
        }
        let edit = self.omnibox.after_input(page, id, input, self.address_hit, self.was_focused)?;
        Ok(edit.map(|(doc, action)| Action::Omnibox(doc, action)))
    }
}
