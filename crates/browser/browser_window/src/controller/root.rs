//! Compose the window scene and bind browser-owned HTML slots to Page surfaces.
//! A window without browser controls presents the child surfaces directly.
use super::{
    browser_ui,
    mounts::{self, Mounts},
    page::{self, Handle, Patch},
    page_presentation::{Document, Placement, Scene, SurfaceUpdate, Thumbnail},
    routing::SurfaceRoute,
    sidebar::Divider,
    tabs::Tabs,
    viewport::{PageInsets, ResizeRequest, Viewport, WindowGeometry},
    views::{BrowserView, FrameLayout, MenuKind, Panel, EMBEDDED_VIEWS},
    DisplayProperties, Output, TOOLBAR,
};
use crate::layout::BrowserLayout;
use base_containers::FlatMap;
use interaction::input_events::{InputEvent, Offset};
use std::{
    io,
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) struct BrowserRoot {
    pub(super) page: Handle,
    view: BrowserView,
    pub(super) regions: browser_ui::controls::InputRegions,
    divider: Divider,
    surfaces: FlatMap<Document, viz::adapter::SurfaceId>,
    thumbnails: FlatMap<Document, Thumbnail>,
    menu: Option<MenuKind>,
    panel: Arc<Panel>,
    dock_bottom: Option<u32>,
    top_colors: FlatMap<Document, u32>,
    load_progress: Option<u8>,
    // Only the active main view can inherit a committed predecessor's pixels.
    paint_holding: Option<(Document, Instant)>,
    // Last usable layout of the main slot. This belongs to the browser
    // Page, independently of which tab currently supplies its pixels.
    pub(super) content_geometry: Option<browser_ui::web_contents::Geometry>,
    target: Option<browser_ui::web_contents::Target>,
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
        let toolbar = pages.html_params(
            TOOLBAR,
            "browser://toolbar",
            "Browser controls",
            &view.document(),
            viewport.widget(),
            display.screen,
            PageInsets {
                safe_area: display.safe_area,
                ..Default::default()
            },
        );
        let page = pages.create(toolbar, Default::default())?;
        Ok(Self {
            page,
            view,
            regions: Default::default(),
            divider: Default::default(),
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

    pub fn layout(&self) -> BrowserLayout {
        self.view.layout
    }

    pub fn expandable(&self) -> bool {
        self.view.expandable()
    }

    /// A queued edit belongs to the tab and document generation presented
    /// by the browser Page at dispatch. Only the selected tab drives the UI.
    pub fn edit_address(
        &mut self,
        tabs: &mut Tabs<Handle>,
        owner: Document,
        edit: browser_ui::omnibox::Action,
    ) -> bool {
        use browser_ui::omnibox::Action::*;
        let selected = tabs.active.id == owner.0;
        let Some(tab) = tabs.get_mut(owner.0).filter(|tab| tab.document() == owner) else {
            return false;
        };
        match edit {
            Changed(text, range) => {
                let acquired = !tab.omnibox.focused;
                tab.edit_address(text, range);
                if !selected || !acquired {
                    return false;
                }
                self.update_focus(tabs, false);
            }
            _ if !selected => return false,
            Focus => {
                tab.omnibox.focus_all();
                self.update_focus(tabs, true);
            }
            Clear => {
                tab.omnibox.clear();
                self.sync(tabs);
            }
            // OmniboxEditModel::OnEscapeKeyPressed (omnibox_edit_model.cc:
            // 1313-1367). Desktop reselects the permanent text. Returning
            // to the site on mobile discards the draft and collapses the bar.
            Revert if !self.expandable() => {
                tab.omnibox.reset(true);
                self.update_address(tabs);
            }
            Blur if !tab.omnibox.focused => return false,
            Blur if !self.expandable() => {
                tab.omnibox.focused = false;
                self.update_focus(tabs, true);
            }
            Cancel | Revert | Blur => {
                tab.omnibox.reset(false);
                self.sync(tabs);
            }
        }
        true
    }

    pub fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    pub fn dismiss_menu(&mut self) -> bool {
        self.menu.take().is_some()
    }

    pub fn toggle_menu(&mut self, kind: MenuKind) {
        self.menu = (self.menu != Some(kind)).then_some(kind);
    }

    /// Keep background tab updates from overwriting an active edit.
    pub fn refresh(&mut self, tabs: &Tabs<Handle>) {
        self.page.patches(self.view.update(tabs));
    }

    pub fn sync(&mut self, tabs: &Tabs<Handle>) {
        self.page.patches(self.view.sync(tabs));
    }

    pub fn update_address(&self, tabs: &Tabs<Handle>) {
        self.page.patch(BrowserView::address(&tabs.active));
    }

    /// A focus change requested by the window updates both the style and
    /// the HTML input in one batch. Native edits already have DOM focus.
    pub fn update_focus(&self, tabs: &Tabs<Handle>, move_focus: bool) {
        let tab = &tabs.active;
        let style = self.view.address_focus(tab);
        if move_focus {
            use browser_ui::omnibox::Update;
            let focus = if tab.omnibox.focused { Update::FocusAll } else { Update::Blur };
            self.page.patches(vec![style, Patch::Omnibox(focus)]);
        } else {
            self.page.patch(style);
        }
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

    /// Use the browser document's last published boxes for this whole hit.
    /// A resize may replace the LocalSurfaceId without changing the document.
    /// Never deliver input to the new producer through a predecessor's box.
    pub fn hit_test(
        &self,
        point: Offset,
        mounts: &Mounts,
        active: Option<Document>,
    ) -> Option<SurfaceRoute> {
        if !self.regions.overlay_at(point) {
            if let Some(route) = mounts.hit_test(point) {
                return Some(route);
            }
        }
        let Some(route) = self.regions.content_at(point) else {
            return Some(SurfaceRoute {
                document: TOOLBAR,
                origin: Offset::default(),
            });
        };
        (active == Some(route.document)
            && !self.holding(route.document)
            && self.shown_document() == active)
            .then_some(route)
    }

    pub fn divider_input(
        &mut self,
        input: &InputEvent,
        point: Option<Offset>,
        mounts: &Mounts,
        width: f64,
        output: &Output,
    ) -> bool {
        let sidebar = mounts
            .sidebar()
            .filter(|_| self.menu.is_none() && point.is_some_and(|p| !self.regions.overlay_at(p)));
        self.divider
            .input(input, sidebar, width, &self.page, output)
    }

    fn tab_switcher_open(&self) -> bool {
        self.view.layout.navigation.at_bottom && self.menu == Some(MenuKind::Tabs)
    }

    pub fn reset_divider(&mut self, output: &Output) {
        self.divider.reset(&self.page, output);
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
                self.tab_switcher_open()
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
        mounts: &mut Mounts,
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
        self.update_progress(tabs.active.status());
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
                    patches.push(mounts::attribute("content", Some(tab.page_id)));
                }
                let target = browser_ui::web_contents::Target {
                    page_id: tab.page_id,
                    document: tab.document(),
                    loading: tab.status().loading,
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
        mounts.embed(&self.surfaces, &mut patches);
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
    mounts: &mut Mounts,
    children: [Option<Document>; EMBEDDED_VIEWS.len()],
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
        live_documents.extend(tab.pages().map(|page| page.document));
        if tab.id != tabs.active.id {
            background_documents.extend(tab.primary_page().map(|page| page.document));
        }
    }
    live_documents.extend(children.iter().skip(1).flatten().copied());
    mounts.collect_documents(&mut live_documents, &mut background_documents);
    let mut placements = Vec::new();
    let mut embedded = Vec::new();
    let mut root_revision = 0;
    let metadata = toolbar
        .as_ref()
        .map(|root| root.regions.drag.clone())
        .unwrap_or_default();
    let tab_switcher_open = toolbar
        .as_ref()
        .is_some_and(|root| root.tab_switcher_open());
    if let Some(browser_ui) = toolbar {
        let document = browser_ui.page.document;
        live_documents.push(document);
        placements.push(Placement {
            document,
            destination: root,
        });
        root_revision = browser_ui.embed(children, mounts, tabs, &geometry, &live_documents);
        embedded.extend(mounts.embedded());
        embedded.extend(browser_ui.bindings.iter().flatten().copied());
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
        metadata,
        root_revision,
    }
}
