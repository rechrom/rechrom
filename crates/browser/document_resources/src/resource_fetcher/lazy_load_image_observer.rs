// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Image targets of Blink's LazyLoadMediaObserver (core/html/media/
//! lazy_load_media_observer.cc:40-64,97-140 at 6c1d401f). Each frame
//! evaluates its monitored elements against its resident layout after
//! lifecycle updates. Resource priority is evaluated separately after layout.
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
    /// CSS pixels. Returns the number of new requests started.
    pub fn UpdateLazyLoadIntersections(
        &self,
        layout: &RefCell<dyn layout::lifecycle::ILayoutEngine>,
        viewport: (f64, f64),
    ) -> usize {
        let lazy_image_nodes = self.html_images.lazy_load_observer.Monitored();
        if lazy_image_nodes.is_empty() {
            return 0;
        }
        let (viewport_width, viewport_height) = viewport;
        let mut near_images = Vec::new();
        {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let _document_lease = layout::lifecycle::DocumentLease::new(document);
            // A shared, already loaded resource can synchronously update a
            // LayoutImage on admission. Release this borrow before dispatch.
            let layout = layout.borrow();
            let Some(output) = layout.Query().Output() else {
                return 0;
            };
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
                    near_images.push(node_id);
                }
            }
        }
        let started = near_images
            .into_iter()
            .map(|node| self.LoadDeferredHTMLImage(node).0)
            .sum::<usize>();
        if started != 0 {
            browser_tracing::instant(
                "input",
                "VisibleLazyImageAdmission",
                &[("started", started as f64)],
            );
        }
        started
    }
}
