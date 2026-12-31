// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Image targets of Blink's LazyLoadMediaObserver (core/html/media/
//! lazy_load_media_observer.cc:40-64,97-140 at 6c1d401f). Each frame
//! evaluates its monitored elements against its resident layout after
//! lifecycle updates. CSS image clients share this pass for prioritization.
use super::*;
use std::collections::BTreeSet;

/// The lazy-load margin when the effective connection type is unknown
/// (core/frame/settings.json5:1101-1103 lazyLoadingImageMarginPxUnknown).
/// Rechrom exposes no ECT estimate yet.
const LAZY_IMAGE_LOADING_DISTANCE_THRESHOLD_PX_UNKNOWN: f64 = 3000.0;

/// LazyLoadImageObserver: the lazily loaded images this Document monitors,
/// by node identity (resolved against the live arena at each step, so a
/// detached or adopted element cannot leave an obsolete geometry owner).
#[derive(Default)]
pub struct LazyLoadImageObserver {
    monitored: RefCell<BTreeSet<u64>>,
}

impl LazyLoadImageObserver {
    /// LazyLoadImageObserver::StartMonitoringNearViewport
    /// (lazy_load_media_observer.cc:40-58).
    pub fn StartMonitoringNearViewport(&self, node_id: u64) {
        self.monitored.borrow_mut().insert(node_id);
    }
    /// LazyLoadImageObserver::StopMonitoring.
    pub fn StopMonitoring(&self, node_id: u64) {
        self.monitored.borrow_mut().remove(&node_id);
    }
    pub fn IsMonitoring(&self, node_id: u64) -> bool {
        self.monitored.borrow().contains(&node_id)
    }
    fn Monitored(&self) -> Vec<u64> {
        self.monitored.borrow().iter().copied().collect()
    }
}

impl DocumentResourceFetcher {
    /// The Document's LazyLoadImageObserver (Document::
    /// EnsureLazyLoadImageObserver).
    pub fn LazyLoadImageObserver(&self) -> &LazyLoadImageObserver {
        &self.html_images.lazy_load_observer
    }

    /// The lazy-load intersection step of this frame, after its lifecycle
    /// (LazyLoadImageObserver's IntersectionObserver delivery ->
    /// LoadIfNearViewport -> ImageLoader::LoadDeferredImage). `layout` is
    /// the frame's resident Layout, `viewport` its layout viewport size in
    /// CSS pixels and `load_event_finished` whether the Document's load
    /// event has fired, used for CSS image priority.
    ///
    /// Returns the number of image loads started or reprioritised.
    pub fn UpdateLazyLoadIntersections(
        &self,
        layout: &RefCell<dyn layout::lifecycle::ILayoutEngine>,
        viewport: (f64, f64),
        load_event_finished: bool,
    ) -> io::Result<usize> {
        if !self.HasViewportImageWork() {
            return Ok(0);
        }
        let margin = if load_event_finished {
            LAZY_IMAGE_LOADING_DISTANCE_THRESHOLD_PX_UNKNOWN
        } else {
            0.0
        };
        let (viewport_width, viewport_height) = viewport;
        let lazy_image_nodes = self.html_images.lazy_load_observer.Monitored();
        let (sources, visible_images) = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let _document_lease = layout::lifecycle::DocumentLease::new(document);
            // A shared, already loaded resource can synchronously update a
            // LayoutImage on admission. Release this borrow before dispatch.
            let layout = layout.borrow();
            let Some(output) = layout.Query().Output() else {
                return Ok(0);
            };
            // ClientRects map through the LayoutView's
            // PaintLayerScrollableArea, which holds the frame's current
            // scroll offset, so they are in the viewport's coordinate space.
            let mut sources = HashSet::new();
            let mut visible_images = Vec::new();
            let mut visibility = HashMap::new();
            let mut is_visible = |index: usize| {
                if !document.IsConnectedToDocument(index) {
                    return false;
                }
                // LayoutInline and generated-content owners may not publish
                // a standalone layout node. Use the nearest flat-tree
                // ancestor which owns geometry; do not continue to a visible
                // body/root after finding an offscreen local owner.
                let mut geometry_owner = Some(index);
                loop {
                    let Some(owner) = geometry_owner else {
                        return false;
                    };
                    if let Some(visible) = visibility.get(&owner) {
                        return *visible;
                    }
                    if let Some(layout_node) = output.Node(document.Node(owner).Id()) {
                        let intersects = layout_node.ClientRects().iter().any(|rect| {
                            rect.width > 0.0
                                && rect.height > 0.0
                                && rect.x < viewport_width + margin
                                && rect.y < viewport_height + margin
                                && rect.x + rect.width > -margin
                                && rect.y + rect.height > -margin
                        });
                        visibility.insert(owner, intersects);
                        return intersects;
                    }
                    geometry_owner = document.FlatTreeParentElement(owner);
                }
            };
            // ComputedStyle owns this sparse consumer index. Keep source
            // order and query geometry only for actual image owners.
            for (index, referenced) in document.ReferencedStyleImageConsumers() {
                if !is_visible(index) {
                    continue;
                }
                sources.extend(
                    referenced
                        .iter()
                        .filter(|source| !source.is_empty())
                        .cloned(),
                );
            }
            // IntersectionGeometry::GetTargetLayoutObject (core/intersection_observer/
            // intersection_geometry.cc:325-347) requires the target's own box.
            // A display:none subtree must not inherit a visible CSS owner's rect.
            // LazyLoadMediaObserver uses half the vertical margin horizontally.
            let vertical = LAZY_IMAGE_LOADING_DISTANCE_THRESHOLD_PX_UNKNOWN;
            let horizontal = vertical / 2.0;
            for node_id in lazy_image_nodes {
                let Some(index) = document.FindNodeById(node_id) else {
                    continue;
                };
                if !document.IsConnectedToDocument(index) {
                    continue;
                }
                let Some(target) = output.Node(node_id) else {
                    continue;
                };
                if target.ClientRects().iter().any(|rect| {
                    // intersection_geometry.cc:647-673. An empty target
                    // inside the root intersects even before it has intrinsic
                    // dimensions. Nonempty targets require positive overlap.
                    if rect.width == 0.0 || rect.height == 0.0 {
                        rect.x <= viewport_width + horizontal
                            && rect.y <= viewport_height + vertical
                            && rect.x + rect.width >= -horizontal
                            && rect.y + rect.height >= -vertical
                    } else {
                        rect.x < viewport_width + horizontal
                            && rect.y < viewport_height + vertical
                            && rect.x + rect.width > -horizontal
                            && rect.y + rect.height > -vertical
                    }
                }) {
                    visible_images.push(node_id);
                }
            }
            (sources, visible_images)
        };
        let (started, prioritized) = self.StartVisibleImageSources(&sources)?;
        let (html_started, html_prioritized) = self.StartVisibleHTMLImages(&visible_images);
        let (started, prioritized) = (started + html_started, prioritized + html_prioritized);
        if started != 0 || prioritized != 0 {
            browser_tracing::instant(
                "input",
                "VisibleLazyImageAdmission",
                &[
                    ("visible_sources", sources.len() as f64),
                    ("started", started as f64),
                    ("prioritized", prioritized as f64),
                ],
            );
        }
        Ok(started + prioritized)
    }
}
