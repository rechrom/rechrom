//! Compose the window scene and bind browser-owned HTML slots to Page surfaces.
//! A window without browser controls presents the child surfaces directly.
use super::{
    chrome, engine, mounted_pages,
    page::{self, Handle, Patch},
    page_presentation::{Document, Placement, Scene, SurfaceUpdate, Thumbnail},
    tabs::Tabs,
    viewport::{PageInsets, ResizeRequest, Viewport, WindowGeometry},
    views::{BrowserView, FrameLayout, MenuKind, Panel, EMBEDDED_VIEWS},
    DisplayProperties, TOOLBAR,
};
use crate::layout::BrowserLayout;
use base_containers::FlatMap;
use std::{
    io,
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) struct BrowserRoot {
    pub(super) page: Handle,
    pub(super) view: BrowserView,
    surfaces: FlatMap<Document, viz::adapter::SurfaceId>,
    thumbnails: FlatMap<Document, Thumbnail>,
    pub(super) menu: Option<MenuKind>,
    panel: Arc<Panel>,
    dock_bottom: Option<u32>,
    top_colors: FlatMap<Document, u32>,
    load_progress: Option<u8>,
    // Only the active main view can inherit a committed predecessor's pixels.
    paint_holding: Option<(Document, Instant)>,
    // Last usable layout of the main slot. This belongs to the browser
    // Page, independently of which tab currently supplies its pixels.
    pub(super) content_geometry: Option<chrome::web_contents::Geometry>,
    target: Option<chrome::web_contents::Target>,
    bindings: [Option<(Document, viz::adapter::SurfaceId)>; EMBEDDED_VIEWS.len()],
}

impl BrowserRoot {
    pub fn new(
        pages: &page::Host,
        layout: BrowserLayout,
        tabs: &Tabs<Handle>,
        viewport: Viewport,
        display: &DisplayProperties,
    ) -> io::Result<Self> {
        let view = BrowserView::new(layout, tabs);
        let toolbar_document = view.document();
        let page = Handle::new(
            pages,
            page::Params {
                #[cfg(feature = "cdp")]
                inspector: Default::default(),
                document: TOOLBAR,
                url: "browser://toolbar".into(),
                initial_title: "Browser controls".into(),
                viewport: viewport.widget(),
                request: loader::network::URLRequest {
                    url: engine::data_url(&toolbar_document),
                    ..Default::default()
                },
                screen: display.screen,
                insets: PageInsets {
                    safe_area: display.safe_area,
                    ..Default::default()
                },
                session_storage: None,
                load_favicon: false,
                // BrowserView owns the tab-strip/navigation backdrops in the root Viz
                // frame. The BrowserView Page draws controls and embeds remote
                // views above those quads, so its own background must preserve alpha.
                transparent: true,
                controls: true,
            },
        )?;
        Ok(Self {
            page,
            view,
            surfaces: FlatMap::new(),
            thumbnails: FlatMap::new(),
            menu: None,
            panel: Arc::default(),
            dock_bottom: None,
            top_colors: FlatMap::new(),
            load_progress: None,
            paint_holding: None,
            content_geometry: None,
            target: None,
            bindings: Default::default(),
        })
    }

    pub fn resize(&self, resize: ResizeRequest, display: &DisplayProperties) {
        let insets = PageInsets {
            safe_area: display.safe_area,
            ..Default::default()
        };
        self.page
            .resize(resize.for_page(resize.viewport.widget(), insets));
    }

    #[cfg(feature = "cdp")]
    pub fn highlight(&self, highlight: Option<crate::inspection::dom::Highlight>) {
        // The workspace starts at the page viewport. Keep the overlay out
        // of content layout, hit testing and script.
        let style = highlight.map_or_else(
            || "display:none".into(),
            |h| {
                let [x, y, x2, y2, _, _, x4, y4] = h.quad;
                let [r, g, b, a] = h.rgba;
                let width = (x2 - x).hypot(y2 - y).max(0.01);
                let height = (x4 - x).hypot(y4 - y).max(0.01);
                format!(
                    "position:absolute;pointer-events:none;z-index:1;left:{x}px;top:{y}px;\
                 width:{width}px;height:{height}px;background:rgba({r},{g},{b},{});\
                 transform-origin:0 0;transform:matrix({},{},{},{},0,0)",
                    a as f32 / 255.,
                    (x2 - x) / width,
                    (y2 - y) / width,
                    (x4 - x) / height,
                    (y4 - y) / height,
                )
            },
        );
        self.page.patch(Patch::Attribute {
            id: "inspector-highlight".into(),
            name: "style".into(),
            value: Some(style),
        });
    }

    pub fn paint_deadline(&self) -> Option<Instant> {
        self.paint_holding.map(|(_, deadline)| deadline)
    }

    pub fn holding(&self, document: Document) -> bool {
        self.paint_holding
            .is_some_and(|(target, _)| target == document)
    }

    pub fn shown_document(&self) -> Option<Document> {
        self.bindings[0].map(|(doc, _)| doc)
    }

    pub fn top_fixed_color(&mut self, document: Document, color: Option<u32>) {
        if let Some(color) = color {
            self.top_colors.insert(document, color);
        } else {
            self.top_colors.remove(&document);
        }
        if self.shown_document() == Some(document) {
            self.page.visual_patch(BrowserView::top_inset(color));
        }
    }

    /// A late eviction cannot remove a replacement surface. Cache previews
    /// for live primary pages, but only repaint an open tab switcher.
    pub fn surface_changed(
        &mut self,
        document: Document,
        update: SurfaceUpdate,
        tabs: &Tabs<Handle>,
    ) -> bool {
        match update {
            SurfaceUpdate::Available(surface) => {
                self.surfaces.insert(document, surface);
                true
            }
            SurfaceUpdate::Evicted(surface) => {
                if self.surfaces.get(&document) != Some(&surface) {
                    return false;
                }
                self.surfaces.remove(&document);
                true
            }
            SurfaceUpdate::Thumbnail(thumbnail) => {
                if tabs.primary_page(document).is_none() {
                    return false;
                }
                self.thumbnails.insert(document, thumbnail);
                self.menu == Some(MenuKind::Tabs)
            }
        }
    }

    // RenderFrameHostManager::CommitPending / RenderWidgetHostImpl::
    // InitializePaintHolding. Start at commit, never during the request.
    pub fn commit_navigation(&mut self, previous: Document, next: Document, allowed: bool) {
        // blink/common/widget/constants.cc, kNewContentRenderingDelay.
        const NEW_CONTENT_RENDERING_DELAY: Duration = Duration::from_secs(4);
        self.paint_holding = (allowed
            && self.shown_document() == Some(previous)
            && !self.surfaces.contains_key(&next))
        .then(|| (next, Instant::now() + NEW_CONTENT_RENDERING_DELAY));
    }

    pub fn update_progress(&mut self, status: &web_contents::PageStatus) {
        if !self.view.layout.navigation.at_bottom {
            return;
        }
        let next = status.loading.then_some(status.load_progress);
        if self.load_progress != next {
            self.load_progress = next;
            self.page.visual_patch(BrowserView::load_progress(next));
        }
    }

    /// Keep the previous Surface during a same-tab navigation, but never
    /// show another tab's pixels or resurrect a dismissed overlay.
    fn embed(
        &mut self,
        documents: [Option<Document>; EMBEDDED_VIEWS.len()],
        mounted: &mut FlatMap<crate::PageId, mounted_pages::Entry>,
        tabs: &Tabs<Handle>,
        geometry: &WindowGeometry,
        live_documents: &[Document],
    ) -> u64 {
        self.top_colors
            .retain(|doc, _| live_documents.contains(doc));
        self.surfaces.retain(|doc, _| live_documents.contains(doc));
        self.thumbnails
            .retain(|doc, _| live_documents.contains(doc));
        let viewport = geometry.root;
        let dock_bottom = geometry.dock_bottom();
        self.update_progress(&tabs.active.contents.status);
        // A tab change, the new frame or the deadline releases this fallback.
        // Unrelated toolbar changes must never renew the deadline.
        self.paint_holding = self.paint_holding.filter(|(target, deadline)| {
            Some(*target) == documents[0]
                && !self.surfaces.contains_key(target)
                && Instant::now() < *deadline
        });
        let mut patches = Vec::new();
        if viewport.toolbar_at_bottom && self.dock_bottom != Some(dock_bottom) {
            self.dock_bottom = Some(dock_bottom);
            let bottom = f64::from(dock_bottom) / viewport.scale;
            for (id, offset) in [
                ("navigation", bottom),
                ("panel", bottom + viewport.toolbar_dip()),
            ] {
                patches.push(Patch::Attribute {
                    id: id.into(),
                    name: "style".into(),
                    value: Some(format!("bottom:{offset}px")),
                });
            }
        }
        let previous_document = self.shown_document();
        for ((binding, id), document) in self.bindings.iter_mut().zip(EMBEDDED_VIEWS).zip(documents)
        {
            let next = document.and_then(|doc| {
                self.surfaces
                    .get(&doc)
                    .map(|&surface| (doc, surface))
                    .or_else(|| {
                        binding
                            .filter(|_| self.paint_holding.is_some_and(|(target, _)| target == doc))
                    })
            });
            let surface = next.map(|(_, surface)| surface);
            if id == EMBEDDED_VIEWS[0] {
                // Navigation targets the selected WebContents even when paint
                // holding still shows its predecessor or it has no frame yet.
                let tab = &tabs.active;
                if self.target.map(|t| t.page_id) != Some(tab.page_id) {
                    patches.push(mounted_pages::attribute("content", Some(tab.page_id)));
                }
                let target = chrome::web_contents::Target {
                    page_id: tab.page_id,
                    document: (tab.id, tab.contents.document_generation()),
                    loading: tab.contents.status.loading,
                };
                if self.target != Some(target) || *binding != next {
                    self.target = Some(target);
                    patches.push(Patch::WebContents {
                        target,
                        binding: next,
                    });
                }
            } else if *binding != next {
                patches.push(Patch::Embed {
                    id: id.into(),
                    surface,
                });
            }
            *binding = next;
        }
        for (&page_id, entry) in mounted.iter_mut() {
            let Some(layout) = entry.layout else { continue };
            let surface = self.surfaces.get(&entry.page.document).copied();
            if surface != entry.surface {
                entry.surface = surface;
                patches.push(Patch::MountedSurface {
                    element: layout.element,
                    page_id,
                    surface,
                });
            }
        }
        // Follow the surface that is actually shown, including paint holding.
        let shown = self.shown_document();
        if viewport.toolbar_at_bottom && shown != previous_document {
            let color = shown.and_then(|doc| self.top_colors.get(&doc).copied());
            patches.push(BrowserView::top_inset(color));
        }
        let next = self.menu.map_or_else(Panel::default, |kind| {
            self.view.panel(kind, tabs, viewport, &self.thumbnails)
        });
        if *self.panel != next {
            self.panel = Arc::new(next);
            patches.push(Patch::Panel(self.panel.clone()));
        }
        self.page.patches(patches)
    }
}

/// Publish only surfaces bound by this root revision. A pending page is
/// live before its first commit, but cannot yet be a visible placement.
pub(super) fn compose(
    geometry: WindowGeometry,
    toolbar: Option<&mut BrowserRoot>,
    tabs: &Tabs<Handle>,
    mounted: &mut FlatMap<crate::PageId, mounted_pages::Entry>,
    children: [Option<Document>; EMBEDDED_VIEWS.len()],
    metadata: &[chrome::DragRegion],
) -> Scene {
    let viewport = geometry.root;
    let FrameLayout {
        root,
        content,
        background: mut browser_root,
    } = FrameLayout::new(viewport, toolbar.as_ref().map(|surface| &surface.view));
    if std::env::var("RECHROM_TRANSPARENT_BACKGROUND").as_deref() == Ok("1") {
        // Preserve the toolbar's explicit opaque quads while leaving the
        // content area behind a transparent Page unfilled. This mirrors
        // DevTools' transparent default-background override for raster
        // parity diagnostics.
        browser_root.background_color = [0; 4];
    }
    let mut live_documents = Vec::new();
    let mut background_documents = Vec::new();
    for tab in tabs.ordered() {
        if let Some(page) = tab.contents.primary_page() {
            live_documents.push(page.document);
            if tab.id != tabs.active.id {
                background_documents.push(page.document);
            }
        }
        if let Some(page) = tab.contents.pending_page() {
            live_documents.push(page.document);
        }
    }
    live_documents.extend(children.iter().skip(1).flatten().copied());
    for entry in mounted.values() {
        live_documents.push(entry.page.document);
        if entry.layout.is_none() {
            background_documents.push(entry.page.document);
        }
    }
    let mut placements = Vec::new();
    let mut embedded = Vec::new();
    let mut root_revision = 0;
    let tab_switcher_open = toolbar
        .as_ref()
        .is_some_and(|root| root.menu == Some(MenuKind::Tabs));
    if let Some(chrome) = toolbar {
        let document = chrome.page.document;
        live_documents.push(document);
        placements.push(Placement {
            document,
            destination: root,
        });
        root_revision = chrome.embed(children, mounted, tabs, &geometry, &live_documents);
        embedded.extend(mounted.values().filter_map(|entry| {
            entry.layout?;
            Some((entry.page.document, entry.surface?))
        }));
        embedded.extend(chrome.bindings.iter().flatten().copied());
    } else {
        // Content-only windows have no BrowserView Page to embed into.
        placements.extend(children.into_iter().flatten().map(|document| Placement {
            document,
            destination: content,
        }));
    }
    Scene {
        // The controller resolves input ownership after embedding releases any paint hold.
        selection_target: None,
        viewport,
        browser_root,
        active_document: children[0],
        placements,
        embedded,
        live_documents,
        background_documents,
        tab_switcher_open,
        metadata: metadata.to_vec(),
        root_revision,
    }
}
