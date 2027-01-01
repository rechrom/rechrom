//! Private WebIDL surface of the browser Page. Only the active content
//! element has a command target. The host supplies this capability to the controls script.
use crate::controller::{
    engine::Viewport,
    page_presentation::Document,
    page::{Event, Patch},
    views::Panel,
};
use browser::page::{Page, PageHostInput};
use interaction::input_events::Offset;
use std::{
    cell::{Cell, RefCell},
    io,
    rc::Rc,
    sync::Arc,
};
use webapi_bindings::idl::{DOMString, IDLResult};

mod controls;

use super::{browser_host, idl};

#[derive(Clone)]
pub(crate) enum Command {
    Navigate(String),
    Back,
    Forward,
    Reload,
    Stop,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Target {
    pub page_id: crate::PageId,
    pub document: Document,
    pub loading: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Geometry {
    pub viewport: Viewport,
    pub origin: Offset,
}

/// A mount point resolved by the trusted root document after layout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MountLayout {
    pub element: &'static str,
    pub page: crate::PageId,
    pub geometry: Geometry,
    pub accepts_input: bool,
}

/// Private, document-scoped input to the controls script. No content
/// Window binding or script-visible surface IDs.
#[derive(Default)]
pub(crate) struct PanelEvents {
    listener: Option<Box<dyn FnMut(Arc<Panel>) -> Vec<Patch>>>,
}

impl PanelEvents {
    fn on_change(&mut self, listener: impl FnMut(Arc<Panel>) -> Vec<Patch> + 'static) {
        self.listener = Some(Box::new(listener));
    }

    pub fn changed(&mut self, panel: Arc<Panel>) -> Option<Vec<Patch>> {
        Some((self.listener.as_mut()?)(panel))
    }
}

struct ControlsScript {
    host: browser_host::BrowserHost,
    panel: PanelEvents,
}

pub(crate) struct WebContentsElement {
    script: RefCell<Option<ControlsScript>>,
    element: dom::Element,
    target: Cell<Target>,
    // The displayed producer can differ from the navigation target during paint holding.
    binding: Cell<Option<(Document, viz::adapter::SurfaceId)>>,
    events: Arc<dyn Fn(Document, Event) + Send + Sync>,
}

impl WebContentsElement {
    /// Read the same untransformed box as the remote layer, even before the
    /// first child Surface exists. Only the main slot sizes a tab.
    pub fn geometry(page: &Page, scale: f64) -> Option<Geometry> {
        let element = crate::controller::page_dom::find_web_contents(page, "content")?;
        Some(Self::box_geometry(page, scale, element)?.0)
    }

    pub fn page_id(page: &Page, element: dom::Element) -> Option<crate::PageId> {
        page.Query().Element(element, |node| crate::PageId::parse(node.Attribute("page")?))?
    }

    pub fn mounts(page: &Page, scale: f64) -> Vec<MountLayout> {
        crate::controller::views::MOUNT_POINTS.iter().filter_map(|&name| {
            let element = crate::controller::page_dom::find_web_contents(page, name)?;
            let id = Self::page_id(page, element)?;
            let (geometry, accepts_input) = Self::box_geometry(page, scale, element)?;
            Some(MountLayout { element: name, page: id, geometry, accepts_input })
        }).collect()
    }

    fn box_geometry(page: &Page, scale: f64, element: dom::Element) -> Option<(Geometry, bool)> {
        let (size, bounds, visible) = page.Query().ElementBox(element, scale)?;
        let origin = Offset {
            x: bounds.x().into(),
            y: bounds.y().into(),
        };
        let viewport = Viewport {
            width: size.width().try_into().ok()?,
            height: size.height().try_into().ok()?,
            scale,
            toolbar_height: 0,
            toolbar_at_bottom: false,
        };
        viewport.valid().then_some((Geometry { viewport, origin }, visible))
    }

    pub fn input_binding(&self) -> Option<(u64, Document)> {
        let (document, _) = self.binding.get()?;
        Some((self.element.Id(), document))
    }

    pub fn install(
        page: &mut Page,
        element: dom::Element,
        target: Target,
        events: Arc<dyn Fn(Document, Event) + Send + Sync>,
    ) -> io::Result<Rc<Self>> {
        let contents = Rc::new(Self {
            script: RefCell::new(None),
            element,
            target: Cell::new(target),
            binding: Cell::new(None),
            events,
        });
        page.Apply(PageHostInput::RegisterNativeScript("controls", controls::bind(contents.clone())))?;
        Ok(contents)
    }

    pub fn panel_changed(&self, model: Arc<Panel>) -> Option<Vec<Patch>> {
        self.script.borrow_mut().as_mut()?.panel.changed(model)
    }

    pub fn dispatch_pending(&self, messages: &mut Vec<browser_host::Input>) {
        if let Some(script) = self.script.borrow_mut().as_mut() {
            for message in messages.drain(..) {
                script.host.dispatch(message);
            }
        }
    }

    pub fn update(
        &self,
        page: &mut Page,
        target: Target,
        binding: Option<(Document, viz::adapter::SurfaceId)>,
    ) -> io::Result<bool> {
        // Keep the embedding revision pending until the script has bound
        // its listeners. The parser can yield after the content element.
        if self.script.borrow().is_none() {
            return Ok(false);
        }
        if self.binding.get() != binding {
            page.Apply(PageHostInput::EmbeddedSurface(self.element, binding.map(|(_, surface)| surface)))?;
            self.binding.set(binding);
        }
        self.target.set(target);
        Ok(true)
    }

    fn send(&self, command: Command) -> IDLResult<()> {
        (self.events)(
            crate::controller::TOOLBAR,
            Event::WebContents(self.target.get().document, command),
        );
        Ok(())
    }
}

impl idl::HTMLWebContentsElementImpl for &WebContentsElement {
    fn navigate(&mut self, url: DOMString) -> IDLResult<()> {
        self.send(Command::Navigate(match url {
            DOMString::Text(text) => text,
            DOMString::Units(units) => String::from_utf16_lossy(&units),
        }))
    }
    fn goBack(&mut self) -> IDLResult<()> {
        self.send(Command::Back)
    }
    fn goForward(&mut self) -> IDLResult<()> {
        self.send(Command::Forward)
    }
    fn reload(&mut self) -> IDLResult<()> {
        self.send(Command::Reload)
    }
    fn stop(&mut self) -> IDLResult<()> {
        self.send(Command::Stop)
    }
    fn isLoading(&mut self) -> IDLResult<bool> {
        Ok(self.target.get().loading)
    }
}
