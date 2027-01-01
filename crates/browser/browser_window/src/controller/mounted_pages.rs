//! Registration and visibility are independent. Only the browser document's
//! layout can make a registered page visible or determine its input origin.
use super::{Controller, Event, Handle, Patch, ResizeRequest, SurfaceRoute, UserEvent};
use crate::{mount::{Action, Request}, PageId};
use crate::controller::{chrome::web_contents::MountLayout, viewport::PageInsets};
use interaction::input_events::Offset;
use std::{io, time::Instant};

pub(super) struct Entry {
    pub page: Handle,
    pub action: Action,
    // A live tool session must stop when another tool takes its mount.
    // Plain mounted pages keep their detached state.
    pub hosted: bool,
    // Requested binding, followed by its last confirmed DOM layout.
    pub element: Option<&'static str>,
    pub layout: Option<MountLayout>,
    pub surface: Option<viz::adapter::SurfaceId>,
}

impl Controller {
    pub(super) fn mounted_event(&mut self, id: PageId, event: Event) {
        let Some(mount) = self.mounted.get(&id) else { return };
        match event {
            Event::ControlActivated { target: Some(id) } => (mount.action)(&id),
            Event::Feedback { mut caret, text_input } if self.mounted_focus == Some(id) => {
                if let (Some(rect), Some(layout)) = (&mut caret, mount.layout) {
                    rect.x += layout.geometry.origin.x;
                    rect.y += layout.geometry.origin.y;
                }
                self.text_input_owner = text_input.as_ref().map(|_| id.document());
                (self.output.notify)(UserEvent::TextInputChanged { caret, state: text_input });
            }
            Event::CursorChanged(cursor) => (self.output.notify)(UserEvent::CursorChanged(cursor)),
            Event::Error(error) => (self.output.notify)(UserEvent::Message(error.json().to_string())),
            _ => {}
        }
    }

    pub(super) fn page_request(&mut self, request: Request) -> io::Result<()> {
        let Some(root) = &self.toolbar else {
            return Ok(());
        };
        match request {
            Request::Mount(id, options) => {
                // The widget starts hidden. Its first visible size comes from
                // the parent's layout, before its first compositor frame.
                let page = self.make_page(
                    id.document(),
                    self.viewport.overlay(),
                    loader::network::URLRequest {
                        url: crate::controller::chrome::data_url(&options.html),
                        ..Default::default()
                    },
                    format!("browser://mount/{id}"),
                    options.title,
                    true,
                    false,
                )?;
                page.visible(false);
                let hosted = options.host.is_some();
                if let Some(host) = options.host {
                    page.patch(Patch::InstallHost(host));
                }
                self.mounted.insert(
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
                if let Some(entry) = self.mounted.get(&id) {
                    entry
                        .page
                        .send(crate::controller::page::Command::HostMessage(message));
                }
                return Ok(());
            }
            Request::Text(id, element, value) => {
                if let Some(entry) = self.mounted.get(&id) {
                    entry.page.patch(Patch::Text { id: element, value });
                }
                return Ok(());
            }
            Request::Bind(element, page) => {
                // Page ids from another window and stale handles cannot
                // displace this window's current page.
                if page.is_some_and(|id| !self.mounted.contains_key(&id)) {
                    return Ok(());
                }
                let mut patches = Vec::new();
                for (&id, entry) in self.mounted.iter_mut() {
                    let Some(old) = entry.element else { continue };
                    if old != element && Some(id) != page {
                        continue;
                    }
                    if old == element && Some(id) == page {
                        return Ok(());
                    }
                    if entry.hosted && old == element && page.is_some() {
                        (entry.action)("close");
                    }
                    self.input_surfaces.SurfaceRemoved(entry.page.document);
                    if self.mounted_focus == Some(id) {
                        self.mounted_focus = None;
                    }
                    entry.page.visible(false);
                    entry.element = None;
                    entry.layout = None;
                    entry.surface = None;
                    patches.push(Patch::Embed {
                        id: old.into(),
                        surface: None,
                    });
                    if old != element {
                        patches.push(attribute(old, None));
                    }
                }
                if let Some(id) = page {
                    self.mounted.get_mut(&id).unwrap().element = Some(element);
                }
                patches.push(attribute(element, page));
                root.page.patches(patches);
                self.set_active_pages();
            }
            Request::Close(id) => {
                let Some(entry) = self.mounted.remove(&id) else {
                    return Ok(());
                };
                self.input_surfaces.SurfaceRemoved(entry.page.document);
                if let Some(element) = entry.element {
                    root.page.patches(vec![
                        Patch::Embed {
                            id: element.into(),
                            surface: None,
                        },
                        attribute(element, None),
                    ]);
                }
                if self.mounted_focus == Some(id) {
                    self.mounted_focus = None;
                    self.set_active_pages();
                }
            }
        }
        self.scene();
        Ok(())
    }

    pub(super) fn apply_mounted_layout(
        &mut self,
        layouts: &[MountLayout],
        resize: Option<ResizeRequest>,
    ) {
        if !layouts
            .iter()
            .any(|l| l.element == "sidebar" && l.accepts_input)
        {
            self.reset_divider();
        }
        for (&id, entry) in self.mounted.iter_mut() {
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
            entry.layout = next;
            if let Some(layout) = next {
                let request =
                    resize.unwrap_or_else(|| ResizeRequest::new(self.viewport, Instant::now()));
                entry
                    .page
                    .resize(request.for_page(layout.geometry.viewport, PageInsets::default()));
            } else {
                self.input_surfaces.SurfaceRemoved(entry.page.document);
                if self.mounted_focus == Some(id) {
                    self.mounted_focus = None;
                }
            }
        }
        for layout in layouts {
            if let Some(entry) = self
                .mounted
                .get(&layout.page)
                .filter(|e| e.layout == Some(*layout))
            {
                self.send_widget_geometry(&entry.page, layout.geometry.origin);
            }
        }
    }

    pub(super) fn mounted_at(&self, point: Offset) -> Option<SurfaceRoute> {
        if self.input_regions.overlay_at(point) {
            return None;
        }
        self.mounted.values().find_map(|entry| {
            let layout = entry.layout?;
            let viewport = layout.geometry.viewport;
            let origin = layout.geometry.origin;
            (layout.accepts_input
                && entry.surface.is_some()
                && point.x >= origin.x
                && point.x < origin.x + viewport.logical_width()
                && point.y >= origin.y
                && point.y < origin.y + f64::from(viewport.height) / viewport.scale)
                .then_some(SurfaceRoute {
                    document: entry.page.document,
                    origin,
                })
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
