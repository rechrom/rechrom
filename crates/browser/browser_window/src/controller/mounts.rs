//! A registered Page survives detachment. The trusted root document alone
//! assigns its slot, viewport and input origin.
use super::{
    chrome::web_contents::{Geometry, MountLayout},
    page::{Command, Event, Handle, Host, Patch},
    page_presentation::Document,
    routing::{InputSurfaceRouting, SurfaceRoute},
    viewport::{PageInsets, ResizeRequest, WindowGeometry},
    Output, UserEvent,
};
use crate::{
    mount::{Action, Request},
    PageId,
};
use base_containers::FlatMap;
use interaction::input_events::Offset;
use std::io;
use viz::adapter::SurfaceId;

#[derive(Default)]
pub(super) struct Mounts {
    entries: FlatMap<PageId, Entry>,
    focused: Option<PageId>,
}

struct Entry {
    page: Handle,
    action: Action,
    hosted: bool,
    // Requested binding, followed by its last confirmed DOM layout.
    element: Option<&'static str>,
    layout: Option<MountLayout>,
    surface: Option<SurfaceId>,
}

impl Entry {
    fn route(&self) -> Option<SurfaceRoute> {
        let layout = self.layout.filter(|layout| layout.accepts_input)?;
        Some(SurfaceRoute {
            document: self.page.document,
            origin: layout.geometry.origin,
        })
    }

    fn detach(&mut self, input: &mut InputSurfaceRouting, patches: &mut Vec<Patch>) {
        let Some(element) = self.element.take() else {
            return;
        };
        input.SurfaceRemoved(self.page.document);
        self.page.visible(false);
        self.layout = None;
        self.surface = None;
        patches.push(Patch::Embed {
            id: element.into(),
            surface: None,
        });
    }
}

impl Mounts {
    pub fn event(&self, id: PageId, event: Event, output: &Output) {
        let Some(entry) = self.entries.get(&id) else {
            return;
        };
        match event {
            Event::ControlActivated { target: Some(id) } => (entry.action)(&id),
            Event::CursorChanged(cursor) if entry.route().is_some() => {
                (output.notify)(UserEvent::CursorChanged(cursor));
            }
            Event::Error(error) => output.message(error.json()),
            _ => {}
        }
    }

    /// Return whether the window needs to publish a new scene.
    pub fn request(
        &mut self,
        request: Request,
        root: &Handle,
        pages: &Host,
        geometry: &WindowGeometry,
        input: &mut InputSurfaceRouting,
    ) -> io::Result<bool> {
        match request {
            Request::Mount(id, options) => {
                let page = pages.create_child(
                    geometry,
                    id.document(),
                    format!("browser://mount/{id}"),
                    options.title,
                    &options.html,
                )?;
                page.visible(false);
                let hosted = options.host.is_some();
                if let Some(host) = options.host {
                    page.patch(Patch::InstallHost(host));
                }
                self.entries.insert(
                    id,
                    Entry {
                        page,
                        action: options.action,
                        hosted,
                        element: None,
                        layout: None,
                        surface: None,
                    },
                );
            }
            #[cfg(any(feature = "devtools-panel", feature = "memory-panel"))]
            Request::Message(id, message) => {
                if let Some(entry) = self.entries.get(&id) {
                    entry.page.send(Command::HostMessage(message));
                }
                return Ok(false);
            }
            Request::Text(id, element, value) => {
                if let Some(entry) = self.entries.get(&id) {
                    entry.page.patch(Patch::Text { id: element, value });
                }
                return Ok(false);
            }
            Request::Bind(element, page) => {
                if !self.bind(element, page, root, input) {
                    return Ok(false);
                }
            }
            Request::Close(id) => {
                let Some(mut entry) = self.entries.remove(&id) else {
                    return Ok(false);
                };
                if let Some(element) = entry.element {
                    let mut patches = Vec::new();
                    entry.detach(input, &mut patches);
                    patches.push(attribute(element, None));
                    root.patches(patches);
                }
            }
        }
        self.release_detached_focus();
        Ok(true)
    }

    fn bind(
        &mut self,
        element: &'static str,
        page: Option<PageId>,
        root: &Handle,
        input: &mut InputSurfaceRouting,
    ) -> bool {
        // An id from another window or a stale handle cannot displace a live Page.
        if let Some(id) = page {
            let Some(entry) = self.entries.get(&id) else {
                return false;
            };
            if entry.element == Some(element) {
                return false;
            }
        }
        let mut patches = Vec::new();
        for (&id, entry) in self.entries.iter_mut() {
            let Some(old) = entry.element else { continue };
            if old == element {
                // A displaced tool session must stop. A plain Page keeps its state.
                if entry.hosted && page.is_some() {
                    (entry.action)("close");
                }
            } else if Some(id) == page {
                patches.push(attribute(old, None));
            } else {
                continue;
            }
            entry.detach(input, &mut patches);
        }
        if let Some(id) = page {
            self.entries.get_mut(&id).unwrap().element = Some(element);
        }
        patches.push(attribute(element, page));
        root.patches(patches);
        true
    }

    /// A late layout from a previous binding cannot reactivate its replacement.
    /// Losing a box or its input permission retires the old widget's routes.
    pub fn apply_layout(
        &mut self,
        layouts: &[MountLayout],
        resize: ResizeRequest,
        pages: &Host,
        input: &mut InputSurfaceRouting,
    ) -> bool {
        for (&id, entry) in self.entries.iter_mut() {
            let Some(element) = entry.element else {
                continue;
            };
            let next = layouts
                .iter()
                .find(|l| l.element == element && l.page == id)
                .copied();
            if entry.layout == next {
                continue;
            }
            if entry.route().is_some() && !next.is_some_and(|l| l.accepts_input) {
                input.SurfaceRemoved(entry.page.document);
            }
            entry.layout = next;
            if let Some(layout) = next {
                entry
                    .page
                    .resize(resize.for_page(layout.geometry.viewport, PageInsets::default()));
                pages.send_widget_geometry(&entry.page, layout.geometry.origin);
            }
        }
        self.release_detached_focus()
    }

    fn release_detached_focus(&mut self) -> bool {
        if self.focused.is_some() && self.focused_page().is_none() {
            self.focused = None;
            return true;
        }
        false
    }

    pub fn focus(&mut self, target: Option<Document>) -> bool {
        let next = target
            .and_then(PageId::from_document)
            .filter(|&id| self.input(id).is_some());
        let changed = self.focused != next;
        self.focused = next;
        changed
    }

    pub fn focused_page(&self) -> Option<&Handle> {
        self.input(self.focused?).map(|(page, _)| page)
    }

    pub fn input(&self, id: PageId) -> Option<(&Handle, SurfaceRoute)> {
        let entry = self.entries.get(&id)?;
        Some((&entry.page, entry.route()?))
    }

    pub fn hit_test(&self, point: Offset) -> Option<SurfaceRoute> {
        self.entries.values().find_map(|entry| {
            entry.surface?;
            let route = entry.route()?;
            let viewport = entry.layout?.geometry.viewport;
            let local = route.local(point);
            (local.x >= 0.0
                && local.x < viewport.logical_width()
                && local.y >= 0.0
                && local.y < viewport.content_height())
            .then_some(route)
        })
    }

    pub fn sidebar(&self) -> Option<Geometry> {
        self.entries.values().find_map(|entry| {
            let layout = entry.layout?;
            (layout.element == "sidebar" && layout.accepts_input).then_some(layout.geometry)
        })
    }

    pub fn pages(&self) -> impl Iterator<Item = &Handle> {
        self.entries.values().map(|entry| &entry.page)
    }

    pub fn placed(&self) -> impl Iterator<Item = (&Handle, Geometry)> {
        self.entries
            .values()
            .filter_map(|entry| Some((&entry.page, entry.layout?.geometry)))
    }

    pub fn visible(&self, visible: bool) {
        for entry in self.entries.values() {
            entry.page.visible(visible && entry.layout.is_some());
        }
    }

    pub fn surface_evicted(&self, id: PageId) {
        if let Some(entry) = self.entries.get(&id) {
            entry.page.surface_evicted();
        }
    }

    #[cfg(feature = "devtools-panel")]
    pub fn has_surface(&self, id: PageId) -> bool {
        self.entries
            .get(&id)
            .is_some_and(|entry| entry.surface.is_some())
    }

    pub fn collect_documents(&self, live: &mut Vec<Document>, background: &mut Vec<Document>) {
        for entry in self.entries.values() {
            live.push(entry.page.document);
            if entry.layout.is_none() {
                background.push(entry.page.document);
            }
        }
    }

    pub fn embed(&mut self, surfaces: &FlatMap<Document, SurfaceId>, patches: &mut Vec<Patch>) {
        for (&page_id, entry) in self.entries.iter_mut() {
            let Some(layout) = entry.layout else { continue };
            let surface = surfaces.get(&entry.page.document).copied();
            if surface != entry.surface {
                entry.surface = surface;
                patches.push(Patch::MountedSurface {
                    element: layout.element,
                    page_id,
                    surface,
                });
            }
        }
    }

    pub fn embedded(&self) -> impl Iterator<Item = (Document, SurfaceId)> + '_ {
        self.entries.values().filter_map(|entry| {
            entry.layout?;
            Some((entry.page.document, entry.surface?))
        })
    }
}

pub(super) fn attribute(element: &str, page: Option<PageId>) -> Patch {
    Patch::Attribute {
        id: element.into(),
        name: "page".into(),
        value: page.map(|id| id.to_string()),
    }
}
