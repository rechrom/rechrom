//! Document-side state of the browser controls, their bindings and layout.
use super::{
    browser_host, omnibox, script::ControlsScript,
    web_contents::{self, Geometry, MountLayout, WebContentsElement},
};
use crate::controller::{
    routing::SurfaceRoute,
    page::{Event, EventSink, Patch},
    page_dom::find_web_contents,
    viewport::{ResizeRequest, Viewport},
    views::{MenuKind, Panel},
    page_presentation::Document,
};
use browser::page::{Page, PageHostInput};
use interaction::input_events::Offset;
use std::{io, rc::Rc, sync::Arc};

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
    Menu(MenuKind),
    Dismiss,
    NewTab,
    CloseActiveTab,
    #[cfg(feature = "devtools-panel")]
    ToggleDevTools,
    ActivateTab(u64),
    CloseTab(u64),
}

#[derive(Default)]
pub struct Controls {
    script: Option<Rc<ControlsScript>>,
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
        let script = match &self.script {
            Some(script) => script,
            None => {
                let Some(node) = find_web_contents(page, "content") else { return Ok(false) };
                let contents = WebContentsElement::new(node, target, events.clone());
                let script = Rc::new(ControlsScript::new(contents, events.clone()));
                let entry = script.clone();
                page.Apply(PageHostInput::RegisterNativeScript("controls", move |window| {
                    entry.install(window)
                }))?;
                self.script.insert(script)
            }
        };
        // The parser can yield between the content element and the script.
        if script.host.borrow().is_none() {
            return Ok(false);
        }
        script.contents.update(page, target, binding)
    }

    pub fn panel_changed(&self, model: Arc<Panel>) -> Option<Vec<Patch>> {
        Some(self.script.as_ref()?.panel.borrow_mut().update(model))
    }

    // The host can post before parsing reaches the script. Deliver in order
    // after binding, without forcing a layout or paint.
    pub fn post(&mut self, input: browser_host::Input) {
        self.messages.push(input);
    }

    pub fn dispatch_pending(&mut self) {
        let Some(script) = &self.script else { return };
        if let Some(host) = script.host.borrow_mut().as_mut() {
            for message in self.messages.drain(..) {
                host.dispatch(message);
            }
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
        let binding = self.script.as_ref().and_then(|s| s.contents.input_binding());
        Some(Event::BrowserLayout {
            viewport,
            content,
            mounts,
            regions: input_regions(page, viewport.scale, binding),
            resize: self.resize.take(),
        })
    }

    pub fn update_address(&self, page: &mut Page, update: &omnibox::Update) -> io::Result<bool> {
        let Some(script) = &self.script else { return Ok(false) };
        script.omnibox.update(page, update)
    }
}
