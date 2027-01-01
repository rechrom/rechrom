//! Document-side state of the browser controls, their bindings and layout.
use crate::{
    contents::{Geometry, MountLayout, Target, WebContentsElement},
    host, omnibox, patch::find_web_contents, script::ControlsScript,
    MenuKind, Navigation, Panel, Patch,
};
use window_compositor::{Document, SurfaceId, SurfaceRoute, Viewport};
use browser::page::{Page, PageHostInput};
use interaction::input_events::Offset;
use std::{io, rc::Rc, sync::Arc};

/// The trusted browser document declares rectangular input planes. Publish
/// them with its layout, never by calling into the document from a hit test.
#[derive(Clone, Default)]
pub struct InputRegions {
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
    WebContents(Document, Navigation),
    Message(host::BrowserMessage),
    #[cfg(feature = "devtools-panel")]
    DevToolsReply { request: u64, ready: bool },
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

pub(crate) type EventSink = Arc<dyn Fn(Action) + Send + Sync>;

/// Only BrowserUI::render issues the installer for the trusted document.
pub struct NativeScript(Target);

impl NativeScript {
    pub(crate) fn new(target: Target) -> Self { Self(target) }

    pub fn mount(self, emit: impl Fn(Action) + Send + Sync + 'static) -> Controls {
        Controls {
            target: self.0,
            events: Arc::new(emit),
            script: None,
            messages: Vec::new(),
            content: None,
            mounts: Vec::new(),
        }
    }
}

pub struct Layout {
    pub viewport: Viewport,
    pub content: Option<Geometry>,
    pub mounts: Vec<MountLayout>,
    pub regions: InputRegions,
}

pub struct Controls {
    target: Target,
    events: EventSink,
    script: Option<Rc<ControlsScript>>,
    messages: Vec<host::Input>,
    content: Option<Geometry>,
    mounts: Vec<MountLayout>,
}

impl Controls {
    /// The parser may yield after the content element and before the script
    /// tag. Register once on this document and let the tag run the installer.
    pub(crate) fn install(&mut self, page: &mut Page) -> io::Result<()> {
        if self.script.is_none() {
            let Some(node) = find_web_contents(page, "content") else { return Ok(()) };
            let contents = WebContentsElement::new(node, self.target, self.events.clone());
            let script = Rc::new(ControlsScript::new(contents, self.events.clone()));
            let entry = script.clone();
            page.Apply(PageHostInput::RegisterNativeScript(crate::script::ID, move |window| {
                entry.install(window)
            }))?;
            self.script = Some(script);
        }
        Ok(())
    }

    pub(crate) fn bind(
        &self,
        page: &mut Page,
        target: Target,
        binding: Option<(Document, SurfaceId)>,
    ) -> io::Result<bool> {
        let Some(script) = self.script.as_ref().filter(|s| s.host.borrow().is_some()) else {
            return Ok(false);
        };
        script.contents.update(page, target, binding)
    }

    pub(crate) fn panel_changed(&self, model: Arc<Panel>) -> Option<Vec<Patch>> {
        Some(self.script.as_ref()?.panel.borrow_mut().update(model))
    }

    // The host can post before parsing reaches the script. Deliver in order
    // after binding, without forcing a layout or paint.
    pub fn post(&mut self, input: host::Input) {
        self.messages.push(input);
    }

    pub(crate) fn dispatch_pending(&mut self) {
        let Some(script) = &self.script else { return };
        if let Some(host) = script.host.borrow_mut().as_mut() {
            for message in self.messages.drain(..) {
                host.dispatch(message);
            }
        }
    }

    /// Layout can produce the first embedding box without a compositor commit.
    /// A new root revision also needs a matching scene even if no boxes moved.
    pub fn layout(&mut self, page: &Page, viewport: Viewport, publish: bool) -> Option<Layout> {
        let content = WebContentsElement::geometry(page, viewport.scale);
        let mounts = WebContentsElement::mounts(page, viewport.scale);
        if !publish && self.content == content && self.mounts == mounts {
            return None;
        }
        self.content = content;
        self.mounts.clone_from(&mounts);
        let binding = self.script.as_ref().and_then(|s| s.contents.input_binding());
        Some(Layout {
            viewport,
            content,
            mounts,
            regions: input_regions(page, viewport.scale, binding),
        })
    }

    pub(crate) fn update_address(&self, page: &mut Page, update: &omnibox::Update) -> io::Result<bool> {
        let Some(script) = &self.script else { return Ok(false) };
        script.omnibox.update(page, update)
    }
}
